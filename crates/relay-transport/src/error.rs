//! Errors produced by the Relay transport layer.

use relay_identity::IdentityError;
use relay_protocol::ProtocolError;

/// Result alias used across the transport layer.
pub type TransportResult<T> = Result<T, TransportError>;

/// Errors that can occur while establishing, using or tearing down a Relay
/// transport connection. Every variant carries enough context for the UI to
/// explain a failure without exposing secrets.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// Binding or configuring a QUIC endpoint failed.
    #[error("quic endpoint error: {0}")]
    Endpoint(#[from] std::io::Error),

    /// Connecting to the peer failed before or during the handshake.
    #[error("quic connect error: {0}")]
    Connect(#[from] quinn::ConnectError),

    /// An established connection was lost, closed or timed out.
    #[error("quic connection error: {0}")]
    Connection(#[from] quinn::ConnectionError),

    /// Reading from a control stream failed.
    #[error("quic stream read error: {0}")]
    Read(#[from] quinn::ReadError),

    /// Writing to a control stream failed.
    #[error("quic stream write error: {0}")]
    Write(#[from] quinn::WriteError),

    /// The peer closed the stream or connection mid-exchange.
    #[error("connection closed unexpectedly")]
    Eof,

    /// The TLS handshake failed or a certificate was rejected.
    #[error("tls error: {0}")]
    Tls(#[from] rustls::Error),

    /// A QUIC or TLS configuration could not be built.
    #[error("tls configuration error: {0}")]
    TlsConfig(String),

    /// The established TLS session could not provide channel binding.
    #[error("TLS channel binding unavailable")]
    ChannelBinding,

    /// A protocol-level error occurred while exchanging messages.
    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    /// An identity document could not be loaded or parsed.
    #[error("identity error: {0}")]
    Identity(#[from] IdentityError),

    /// The peer presented no usable certificate chain.
    #[error("peer presented no certificate")]
    NoPeerCertificate,

    /// The endpoint was shut down and accepts no more connections.
    #[error("endpoint closed")]
    EndpointClosed,

    /// The peer reported a protocol error during the handshake.
    #[error("peer error [{code}]: {message}")]
    PeerError {
        /// Machine-readable error code from the peer.
        code: String,
        /// Human-readable message from the peer, no secrets.
        message: String,
    },
}

impl TransportError {
    /// Whether this error means the peer's *identity changed* — its
    /// certificate no longer matches the pinned one, or it announced a
    /// different device identifier than the certificate it presented — as
    /// opposed to a transient network failure.
    ///
    /// Detection is string-based over the full error chain: the pinning
    /// verifier and the handshake cross-check produce these exact markers.
    #[must_use]
    pub fn is_identity_change(&self) -> bool {
        fn flagged(error: &(dyn std::error::Error + 'static)) -> bool {
            let text = error.to_string();
            if text.contains("certificate mismatch") || text.contains("identity_changed") {
                return true;
            }
            let mut source = error.source();
            while let Some(next) = source {
                let text = next.to_string();
                if text.contains("certificate mismatch") || text.contains("identity_changed") {
                    return true;
                }
                source = next.source();
            }
            false
        }
        flagged(self)
    }
}
