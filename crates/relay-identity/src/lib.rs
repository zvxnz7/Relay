//! Persistent device identity for Relay.
//!
//! Every device (controller or agent) owns a long-lived Ed25519 key pair and
//! a self-signed certificate. The stable *device identifier* is the hex
//! SHA-256 of the SubjectPublicKeyInfo DER, so it stays stable across
//! certificate regeneration as long as the key is kept.
//!
//! Identity material is stored as a single JSON document with restrictive
//! file permissions: `0600` on Unix, and an owner+SYSTEM-only DACL on
//! Windows. Private keys are never logged.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Errors that can occur while creating or loading a device identity.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// Filesystem or IO failure.
    #[error("identity IO error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (de)serialisation failure.
    #[error("identity JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// Certificate or key generation failure.
    #[error("identity crypto error: {0}")]
    Crypto(String),
    /// The stored identity is missing or malformed.
    #[error("invalid identity document: {0}")]
    Invalid(String),
}

/// File name of the persisted identity document.
pub const IDENTITY_FILE_NAME: &str = "identity.json";

/// Fixed DER prefix of an Ed25519 SubjectPublicKeyInfo.
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// DNS name used for pairing-mode TLS connections (any agent answers it).
pub const PAIRING_TLS_NAME: &str = "relay-agent.local";

/// A device's persistent cryptographic identity.
#[derive(Clone)]
pub struct DeviceIdentity {
    key_pem: String,
    cert_pem: String,
    cert_der: Vec<u8>,
    device_id: String,
}

impl std::fmt::Debug for DeviceIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DeviceIdentity")
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

/// The on-disk representation of a [`DeviceIdentity`].
#[derive(Serialize, Deserialize)]
struct IdentityDocument {
    version: u16,
    device_id: String,
    key_pem: String,
    cert_pem: String,
}

impl DeviceIdentity {
    /// Generates a fresh Ed25519 identity with a self-signed certificate.
    ///
    /// The certificate carries two DNS SANs: the generic pairing name
    /// (`relay-agent.local`) and the identity-derived name
    /// (`relay-<fingerprint12>.local`) used for pinned paired connections.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::Crypto`] when key or certificate generation
    /// fails.
    pub fn generate() -> Result<Self, IdentityError> {
        let key_pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)
            .map_err(|e| IdentityError::Crypto(format!("key generation: {e}")))?;

        let device_id = spki_fingerprint(key_pair.public_key_raw());
        let fingerprint = short_fingerprint(&device_id);

        let mut params = rcgen::CertificateParams::new(vec![
            PAIRING_TLS_NAME.to_owned(),
            format!("relay-{fingerprint}.local"),
        ])
        .map_err(|e| IdentityError::Crypto(format!("certificate params: {e}")))?;

        params.key_usages = vec![
            rcgen::KeyUsagePurpose::DigitalSignature,
            rcgen::KeyUsagePurpose::KeyCertSign,
        ];
        params.extended_key_usages = vec![
            rcgen::ExtendedKeyUsagePurpose::ServerAuth,
            rcgen::ExtendedKeyUsagePurpose::ClientAuth,
        ];

        let certificate = params
            .self_signed(&key_pair)
            .map_err(|e| IdentityError::Crypto(format!("self-signing: {e}")))?;

        Ok(Self {
            key_pem: key_pair.serialize_pem(),
            cert_pem: certificate.pem(),
            cert_der: certificate.der().to_vec(),
            device_id,
        })
    }

    /// Rebuilds an identity from previously persisted PEM material.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::Invalid`] when the PEMs are missing or
    /// inconsistent, or [`IdentityError::Crypto`] when parsing fails.
    pub fn from_pem(key_pem: &str, cert_pem: &str) -> Result<Self, IdentityError> {
        use rustls_pki_types::CertificateDer;
        use rustls_pki_types::pem::PemObject;

        let key_pair = rcgen::KeyPair::from_pem(key_pem)
            .map_err(|e| IdentityError::Crypto(format!("key parse: {e}")))?;
        let device_id = spki_fingerprint(key_pair.public_key_raw());
        let cert_der = CertificateDer::from_pem_slice(cert_pem.as_bytes())
            .map_err(|e| IdentityError::Crypto(format!("certificate parse: {e}")))?;
        if device_id_from_cert_der(cert_der.as_ref())? != device_id {
            return Err(IdentityError::Invalid(
                "certificate does not match private key".into(),
            ));
        }
        Ok(Self {
            key_pem: key_pem.to_owned(),
            cert_pem: cert_pem.to_owned(),
            cert_der: cert_der.as_ref().to_vec(),
            device_id,
        })
    }

    /// The stable device identifier: hex SHA-256 of the SPKI DER.
    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// First 12 hex characters of the device identifier, for display and
    /// TLS names.
    #[must_use]
    pub fn fingerprint_short(&self) -> String {
        short_fingerprint(&self.device_id)
    }

    /// The TLS server name for pinned, paired connections to this device.
    #[must_use]
    pub fn tls_server_name(&self) -> String {
        format!("relay-{}.local", self.fingerprint_short())
    }

    /// PEM-encoded private key. Never log this.
    #[must_use]
    pub fn key_pem(&self) -> &str {
        &self.key_pem
    }

    /// PEM-encoded self-signed certificate.
    #[must_use]
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// DER-encoded certificate (empty when rebuilt from PEM without parsing).
    #[must_use]
    pub fn cert_der(&self) -> &[u8] {
        &self.cert_der
    }

    /// Path of the identity document inside `directory`.
    #[must_use]
    pub fn identity_path(directory: &Path) -> PathBuf {
        directory.join(IDENTITY_FILE_NAME)
    }

    /// Loads the identity from `directory`, creating and storing a fresh one
    /// when none exists.
    ///
    /// # Errors
    ///
    /// Propagates IO, JSON and crypto errors from loading or generation.
    pub fn load_or_create(directory: &Path) -> Result<Self, IdentityError> {
        use fs2::FileExt;
        ensure_identity_directory(directory)?;
        // The desktop and the CLI may start at the same time.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(".identity.lock"))?;
        lock.lock_exclusive()?;
        let path = Self::identity_path(directory);
        if path.exists() {
            tracing::debug!(path = %path.display(), "loading device identity");
            return Self::load(directory);
        }
        tracing::info!(path = %path.display(), "generating new device identity");
        let identity = Self::generate()?;
        identity.save(directory)?;
        Ok(identity)
    }

    /// Loads the persisted identity.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityError::Invalid`] when the document is missing or
    /// has the wrong shape.
    pub fn load(directory: &Path) -> Result<Self, IdentityError> {
        let path = Self::identity_path(directory);
        let raw = fs::read_to_string(&path)?;
        let document: IdentityDocument = serde_json::from_str(&raw)?;
        if document.version != 1 {
            return Err(IdentityError::Invalid(format!(
                "unsupported identity document version {}",
                document.version
            )));
        }
        let identity = Self::from_pem(&document.key_pem, &document.cert_pem)?;
        if identity.device_id != document.device_id {
            return Err(IdentityError::Invalid(format!(
                "stored device id {} does not match key {}",
                document.device_id, identity.device_id
            )));
        }
        Ok(identity)
    }

    /// Atomically persists the identity with restrictive permissions.
    ///
    /// # Errors
    ///
    /// Propagates IO and permission errors before writing private key material.
    pub fn save(&self, directory: &Path) -> Result<(), IdentityError> {
        use std::io::Write;
        ensure_identity_directory(directory)?;

        let document = IdentityDocument {
            version: 1,
            device_id: self.device_id.clone(),
            key_pem: self.key_pem.clone(),
            cert_pem: self.cert_pem.clone(),
        };
        let json = serde_json::to_string_pretty(&document)?;

        let path = Self::identity_path(directory);
        let temp = {
            let mut name = path.as_os_str().to_os_string();
            name.push(".tmp");
            PathBuf::from(name)
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)?;
        restrict_private_file(&temp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &path)?;
        Ok(())
    }
}

/// Computes the hex SHA-256 fingerprint of an Ed25519 SPKI DER.
fn spki_fingerprint(public_key_raw: &[u8]) -> String {
    let mut spki = Vec::with_capacity(ED25519_SPKI_PREFIX.len() + public_key_raw.len());
    spki.extend_from_slice(&ED25519_SPKI_PREFIX);
    spki.extend_from_slice(public_key_raw);
    hex_encode(&Sha256::digest(spki))
}

/// Extracts the raw 32-byte Ed25519 public key from an X.509 certificate
/// DER.
///
/// Relay identities are always Ed25519; any other key shape is rejected so
/// callers never mix fingerprinting schemes.
///
/// # Errors
///
/// Returns [`IdentityError::Crypto`] when the DER is not a parsable
/// certificate and [`IdentityError::Invalid`] when the public key is not a
/// 32-byte Ed25519 key.
pub fn public_key_raw_from_cert_der(cert_der: &[u8]) -> Result<Vec<u8>, IdentityError> {
    use x509_parser::asn1_rs::FromDer;
    use x509_parser::certificate::X509Certificate;

    let (remaining, certificate) = X509Certificate::from_der(cert_der)
        .map_err(|error| IdentityError::Crypto(format!("certificate parse: {error}")))?;
    let subject_public_key_info = &certificate.tbs_certificate.subject_pki;
    if !remaining.is_empty()
        || subject_public_key_info.raw.len() != ED25519_SPKI_PREFIX.len() + 32
        || !subject_public_key_info
            .raw
            .starts_with(&ED25519_SPKI_PREFIX)
    {
        return Err(IdentityError::Invalid(
            "expected a canonical Ed25519 certificate".into(),
        ));
    }
    let raw_key = subject_public_key_info.subject_public_key.data.as_ref();
    if raw_key.len() != 32 {
        return Err(IdentityError::Invalid(format!(
            "expected a 32-byte Ed25519 public key, got {} bytes",
            raw_key.len()
        )));
    }
    Ok(raw_key.to_vec())
}

/// Derives the stable device identifier from a peer's X.509 certificate.
///
/// This is the same value [`DeviceIdentity::device_id`] reports for the
/// matching private key: the hex SHA-256 of the Ed25519 SubjectPublicKeyInfo
/// DER. It lets a controller confirm that a device identifier claimed in a
/// protocol message matches the certificate actually presented on the
/// connection.
///
/// # Errors
///
/// Propagates [`public_key_raw_from_cert_der`] errors.
pub fn device_id_from_cert_der(cert_der: &[u8]) -> Result<String, IdentityError> {
    Ok(spki_fingerprint(&public_key_raw_from_cert_der(cert_der)?))
}

/// Parses a PEM-encoded certificate into its DER representation.
///
/// Used to recover the pinned DER of a peer from the PEM stored in the
/// trust store.
///
/// # Errors
///
/// Returns [`IdentityError::Crypto`] when the PEM holds no parsable
/// certificate.
pub fn cert_der_from_pem(cert_pem: &str) -> Result<Vec<u8>, IdentityError> {
    use rustls_pki_types::CertificateDer;
    use rustls_pki_types::pem::PemObject;

    CertificateDer::from_pem_slice(cert_pem.as_bytes())
        .map(|der| der.as_ref().to_vec())
        .map_err(|error| IdentityError::Crypto(format!("certificate parse: {error}")))
}

/// Encodes a DER certificate as PEM (`BEGIN CERTIFICATE` … `END CERTIFICATE`).
///
/// Used to store a peer's pinned certificate in the trust store, which keeps
/// PEM; the inverse of [`cert_der_from_pem`].
#[must_use]
pub fn cert_pem_from_der(cert_der: &[u8]) -> String {
    use base64::Engine as _;
    use std::fmt::Write as _;

    let encoded = base64::engine::general_purpose::STANDARD.encode(cert_der);
    let mut pem = String::with_capacity(encoded.len() + encoded.len() / 64 + 64);
    pem.push_str("-----BEGIN CERTIFICATE-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        let _ = writeln!(pem, "{}", std::str::from_utf8(chunk).expect("base64 ascii"));
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

/// First 12 hex characters of a fingerprint.
fn short_fingerprint(fingerprint: &str) -> String {
    fingerprint.chars().take(12).collect()
}

/// Lowercase hex encoding.
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

// Restrict newly created directories without changing permissions on an
// existing directory supplied by the user.
fn ensure_identity_directory(directory: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(directory)
    }
}

/// Sets file permissions: owner-only on Unix, owner+SYSTEM DACL on Windows.
pub fn restrict_private_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
        use windows_sys::Win32::Security::{OBJECT_SECURITY_INFORMATION, SetFileSecurityW};

        // SECURITY_DACLSecurityInformation (winnt.h: 0x00000004).
        const DACL_SECURITY_INFORMATION: OBJECT_SECURITY_INFORMATION = 4;

        // Owner + SYSTEM only; protected DACL so nothing is inherited.
        let sddl: Vec<u16> = "D:P(A;;GA;;;SY)(A;;GA;;;OW)"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let path_w: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        // Safety: both buffers are NUL-terminated and outlive the calls; the
        // security descriptor is freed below.
        unsafe {
            let mut security_descriptor = std::ptr::null_mut();
            let converted = ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1, // SDDL_REVISION_1
                &mut security_descriptor,
                std::ptr::null_mut(),
            );
            if converted == 0 || security_descriptor.is_null() {
                return Err(std::io::Error::last_os_error());
            }

            let applied = SetFileSecurityW(
                path_w.as_ptr(),
                DACL_SECURITY_INFORMATION,
                security_descriptor,
            );
            let error = (applied == 0).then(std::io::Error::last_os_error);
            LocalFree(security_descriptor);
            if let Some(error) = error {
                return Err(error);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
    Ok(())
}

/// The Relay role a data directory belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataRole {
    /// The controller (desktop application) identity and data.
    Controller,
    /// A remote agent identity and data.
    Agent,
}

impl DataRole {
    /// Directory name segment for this role.
    #[must_use]
    pub fn segment(&self) -> &'static str {
        match self {
            Self::Controller => "controller",
            Self::Agent => "agent",
        }
    }
}

/// Returns the default Relay data directory for `role`.
///
/// An absolute `RELAY_DATA_DIR` overrides the base directory for isolated
/// deployments and tests. Otherwise use the platform configuration directory.
/// Each role has a separate subdirectory.
#[must_use]
pub fn default_data_dir(role: DataRole) -> PathBuf {
    std::env::var_os("RELAY_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Relay")
        .join(role.segment())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_excludes_private_key() {
        let identity = DeviceIdentity::generate().expect("identity");
        let output = format!("{identity:?}");
        assert!(output.contains(identity.device_id()));
        assert!(!output.contains(identity.key_pem()));
        assert!(!output.contains("PRIVATE KEY"));
    }

    #[test]
    fn generated_identity_has_stable_shape() {
        let identity = DeviceIdentity::generate().expect("generate");
        assert_eq!(identity.device_id().len(), 64);
        assert!(identity.device_id().chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(identity.fingerprint_short().len(), 12);
        assert!(
            identity
                .tls_server_name()
                .starts_with(&format!("relay-{}", identity.fingerprint_short()))
        );
        assert!(identity.cert_pem().contains("BEGIN CERTIFICATE"));
        assert!(identity.key_pem().contains("PRIVATE KEY"));
    }

    #[test]
    fn device_id_is_derived_from_the_public_key() {
        let first = DeviceIdentity::generate().expect("generate");
        let second = DeviceIdentity::generate().expect("generate");
        assert_ne!(first.device_id(), second.device_id());

        // Rebuilding from the same PEMs yields the same device id.
        let rebuilt =
            DeviceIdentity::from_pem(first.key_pem(), first.cert_pem()).expect("from pem");
        assert_eq!(rebuilt.device_id(), first.device_id());
    }

    #[test]
    fn mismatched_certificate_and_private_key_are_rejected() {
        let first = DeviceIdentity::generate().unwrap();
        let second = DeviceIdentity::generate().unwrap();
        assert!(DeviceIdentity::from_pem(first.key_pem(), second.cert_pem()).is_err());
    }

    #[test]
    fn concurrent_creation_uses_one_identity() {
        let directory = std::env::temp_dir().join(format!(
            "relay-identity-concurrent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let barrier = std::sync::Barrier::new(4);
        let ids = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        DeviceIdentity::load_or_create(&directory)
                            .unwrap()
                            .device_id()
                            .to_owned()
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(ids.iter().all(|id| id == &ids[0]));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn identity_round_trips_through_disk() {
        let directory =
            std::env::temp_dir().join(format!("relay-identity-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);

        let identity = DeviceIdentity::load_or_create(&directory).expect("load or create");
        let reloaded = DeviceIdentity::load(&directory).expect("load");
        assert_eq!(reloaded.device_id(), identity.device_id());
        assert_eq!(reloaded.key_pem(), identity.key_pem());
        assert!(!reloaded.cert_der().is_empty());
        assert_eq!(reloaded.cert_der(), identity.cert_der());

        // A second load_or_create must not regenerate.
        let again = DeviceIdentity::load_or_create(&directory).expect("load or create");
        assert_eq!(again.device_id(), identity.device_id());

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn device_id_from_certificate_matches_the_key_identity() {
        let identity = DeviceIdentity::generate().expect("generate");
        let derived = device_id_from_cert_der(identity.cert_der()).expect("derive from cert");
        assert_eq!(derived, identity.device_id());

        // A different certificate yields a different device id.
        let other = DeviceIdentity::generate().expect("generate");
        let other_derived = device_id_from_cert_der(other.cert_der()).expect("derive from cert");
        assert_eq!(other_derived, other.device_id());
        assert_ne!(derived, other_derived);
    }

    #[test]
    fn certificate_pem_round_trips_through_der() {
        let identity = DeviceIdentity::generate().expect("generate");
        let pem = cert_pem_from_der(identity.cert_der());
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(pem.contains("-----END CERTIFICATE-----"));

        let recovered = cert_der_from_pem(&pem).expect("pem round trip");
        assert_eq!(recovered, identity.cert_der());
    }

    #[test]
    fn garbage_certificate_is_rejected() {
        assert!(device_id_from_cert_der(&[0x30, 0x00, 0xff]).is_err());
        assert!(device_id_from_cert_der(&[]).is_err());
        assert!(public_key_raw_from_cert_der(b"not a certificate").is_err());
    }

    #[test]
    fn certificate_requires_canonical_ed25519_spki_and_no_trailing_data() {
        let identity = DeviceIdentity::generate().unwrap();
        let mut der = identity.cert_der().to_vec();
        der.push(0);
        assert!(device_id_from_cert_der(&der).is_err());
        der.pop();
        let offset = der
            .windows(ED25519_SPKI_PREFIX.len())
            .position(|window| window == ED25519_SPKI_PREFIX)
            .unwrap();
        der[offset + 8] ^= 1;
        assert!(device_id_from_cert_der(&der).is_err());
    }

    #[test]
    fn corrupted_identity_document_is_rejected() {
        let directory =
            std::env::temp_dir().join(format!("relay-identity-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("mkdir");
        fs::write(DeviceIdentity::identity_path(&directory), "{ not json").expect("write");

        assert!(DeviceIdentity::load(&directory).is_err());
        let _ = fs::remove_dir_all(&directory);
    }
}
