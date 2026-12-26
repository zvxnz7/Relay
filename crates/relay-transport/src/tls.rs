//! rustls configuration for Relay's QUIC transport.
//!
//! Relay uses mutual TLS with self-signed Ed25519 identity certificates and
//! no CA hierarchy. Trust is established by *pinning*: after pairing, the
//! peer certificate must be byte-identical to the certificate stored at
//! pairing time. Before pairing, both sides accept any certificate so an
//! unknown device can introduce itself; the application layer then decides
//! whether to start a pairing exchange.
//!
//! Signature verification is delegated to rustls's ring-backed WebPKI
//! helpers, restricted to the single scheme Relay identities use (Ed25519).

use std::sync::Arc;

use relay_identity::DeviceIdentity;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme,
};

use crate::error::{TransportError, TransportResult};

/// The only signature scheme Relay identities use.
const RELAY_SIGNATURE_SCHEMES: &[SignatureScheme] = &[SignatureScheme::ED25519];

/// The process-wide ring [`rustls::crypto::CryptoProvider`].
///
/// `default_provider()` is deprecated (it predates post-quantum key
/// exchange), but it is still the constructor quinn itself uses for its
/// default configuration, and Relay runs on a LAN where post-quantum key
/// exchange adds nothing. Keeping one provider avoids per-handshake
/// allocation.
fn relay_provider() -> Arc<rustls::crypto::CryptoProvider> {
    use std::sync::OnceLock;

    static PROVIDER: OnceLock<Arc<rustls::crypto::CryptoProvider>> = OnceLock::new();
    PROVIDER
        .get_or_init(|| {
            #[allow(deprecated)]
            Arc::new(rustls::crypto::ring::default_provider())
        })
        .clone()
}

/// Verifies a TLS 1.2 handshake signature against the peer certificate.
fn verify_tls12(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls12_signature(
        message,
        cert,
        dss,
        &relay_provider().signature_verification_algorithms,
    )
}

/// Verifies a TLS 1.3 handshake signature against the peer certificate.
fn verify_tls13(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls13_signature(
        message,
        cert,
        dss,
        &relay_provider().signature_verification_algorithms,
    )
}

/// Accepts any peer certificate on the client side.
///
/// Used while an agent is not trusted yet (pairing phase): the controller
/// completes the handshake so the agent can introduce itself, and the
/// application layer decides whether to pair.
#[derive(Debug, Clone, Copy, Default)]
pub struct AcceptAnyVerifier;

impl ServerCertVerifier for AcceptAnyVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        RELAY_SIGNATURE_SCHEMES.to_vec()
    }
}

/// Requires the peer certificate to be byte-identical to a pinned one.
///
/// Used for paired devices: any change to the agent's certificate (even a
/// re-issued one from a new key) fails the handshake.
#[derive(Debug, Clone)]
pub struct PinnedVerifier {
    pinned_cert_der: Vec<u8>,
}

impl PinnedVerifier {
    /// Builds a verifier that only accepts `pinned_cert_der`.
    #[must_use]
    pub fn new(pinned_cert_der: &[u8]) -> Self {
        Self {
            pinned_cert_der: pinned_cert_der.to_vec(),
        }
    }

    /// The pinned certificate DER.
    #[must_use]
    pub fn pinned_cert_der(&self) -> &[u8] {
        &self.pinned_cert_der
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.pinned_cert_der.as_slice() {
            return Ok(ServerCertVerified::assertion());
        }
        let presented = relay_identity::device_id_from_cert_der(end_entity.as_ref())
            .unwrap_or_else(|_| "<unparsable>".to_owned());
        let expected = relay_identity::device_id_from_cert_der(&self.pinned_cert_der)
            .unwrap_or_else(|_| "<unparsable>".to_owned());
        Err(rustls::Error::General(format!(
            "certificate mismatch: peer presented device {presented}, pinned device {expected}"
        )))
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        RELAY_SIGNATURE_SCHEMES.to_vec()
    }
}

/// Accepts any client certificate on the agent's server side.
///
/// Trust is enforced by the application layer after the handshake: an
/// untrusted controller is kept in a pairing-only state, and a trusted
/// controller's certificate is checked against the pinned certificate.
#[derive(Debug, Clone, Copy, Default)]
pub struct AcceptAnyClientVerifier;

impl ClientCertVerifier for AcceptAnyClientVerifier {
    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        RELAY_SIGNATURE_SCHEMES.to_vec()
    }
}

/// The device's certificate chain (a single self-signed certificate).
fn certificate_chain(identity: &DeviceIdentity) -> Vec<CertificateDer<'static>> {
    vec![CertificateDer::from(identity.cert_der().to_vec())]
}

/// The device's private key, parsed from its PEM document.
fn private_key(identity: &DeviceIdentity) -> TransportResult<PrivateKeyDer<'static>> {
    use rustls::pki_types::pem::PemObject;

    PrivateKeyDer::from_pem_slice(identity.key_pem().as_bytes())
        .map_err(|error| TransportError::TlsConfig(format!("key parse: {error}")))
}

/// Builds the agent's TLS server configuration from its identity.
///
/// The agent presents its own certificate and accepts any client
/// certificate; trust decisions happen above the transport layer.
///
/// # Errors
///
/// Returns [`TransportError::TlsConfig`] when the key cannot be parsed and
/// [`TransportError::Tls`] when the configuration is rejected.
pub fn server_config(identity: &DeviceIdentity) -> TransportResult<ServerConfig> {
    ServerConfig::builder_with_provider(relay_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| TransportError::TlsConfig(error.to_string()))?
        .with_client_cert_verifier(Arc::new(AcceptAnyClientVerifier))
        .with_single_cert(certificate_chain(identity), private_key(identity)?)
        .map_err(TransportError::Tls)
}

/// Builds a controller TLS client configuration for *pairing mode*.
///
/// Any agent certificate is accepted (the device is not trusted yet) and the
/// controller presents its own identity certificate.
///
/// # Errors
///
/// Propagates the identity errors for the local certificate and key.
pub fn client_config_pairing(identity: &DeviceIdentity) -> TransportResult<ClientConfig> {
    client_config_with_verifier(identity, Arc::new(AcceptAnyVerifier))
}

/// Builds a controller TLS client configuration for *pinned mode*.
///
/// The agent's certificate must be byte-identical to `pinned_cert_der`.
///
/// # Errors
///
/// Propagates the identity errors for the local certificate and key.
pub fn client_config_pinned(
    identity: &DeviceIdentity,
    pinned_cert_der: &[u8],
) -> TransportResult<ClientConfig> {
    client_config_with_verifier(identity, Arc::new(PinnedVerifier::new(pinned_cert_der)))
}

fn client_config_with_verifier(
    identity: &DeviceIdentity,
    verifier: Arc<dyn ServerCertVerifier>,
) -> TransportResult<ClientConfig> {
    ClientConfig::builder_with_provider(relay_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| TransportError::TlsConfig(error.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(certificate_chain(identity), private_key(identity)?)
        .map_err(TransportError::Tls)
}
