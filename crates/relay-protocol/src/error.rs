//! Structured protocol errors.

use crate::frame::MAX_FRAME_BYTES;

/// Result alias used across the protocol layer.
pub type ProtocolResult<T> = Result<T, ProtocolError>;

/// Errors that can occur while framing, decoding or validating protocol
/// messages. Every variant carries enough context for the UI to explain a
/// failure without exposing secrets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// The peer closed the connection (or the stream ended) mid-exchange.
    #[error("connection closed unexpectedly")]
    Eof,

    /// Bytes could not be decoded as a valid frame or message.
    #[error("malformed protocol data: {0}")]
    Malformed(String),

    /// A frame exceeded the bounded size limit.
    #[error("frame of {len} bytes exceeds the {max} byte limit")]
    Oversized { len: usize, max: usize },

    /// The peer announced a protocol version we do not support.
    #[error("protocol version mismatch: peer announced {peer}, supported versions are {supported}")]
    VersionMismatch { peer: u16, supported: &'static str },

    /// A message arrived that is not valid in the current connection state
    /// (for example control traffic from an unpaired peer).
    #[error("unexpected message: {0}")]
    Unexpected(String),

    /// The peer's identity changed after trust was established.
    #[error("device identity changed: expected {expected}, peer presented {presented}")]
    IdentityChanged { expected: String, presented: String },

    /// Serialisation or deserialisation failed.
    #[error("protocol codec error: {0}")]
    Codec(String),
}

impl ProtocolError {
    /// A short machine-readable code, used in [`crate::message::Message::Error`]
    /// and in logs. Never contains secrets.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Eof => "eof",
            Self::Malformed(_) => "malformed",
            Self::Oversized { .. } => "oversized",
            Self::VersionMismatch { .. } => "version_mismatch",
            Self::Unexpected(_) => "unexpected",
            Self::IdentityChanged { .. } => "identity_changed",
            Self::Codec(_) => "codec",
        }
    }
}

impl From<postcard::Error> for ProtocolError {
    fn from(error: postcard::Error) -> Self {
        Self::Codec(error.to_string())
    }
}

/// The default maximum frame size, re-exported for convenience in tests.
pub const fn default_max_frame_bytes() -> usize {
    MAX_FRAME_BYTES
}
