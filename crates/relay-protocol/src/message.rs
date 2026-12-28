//! Protocol messages and version compatibility.

use serde::{Deserialize, Serialize};

use crate::error::{ProtocolError, ProtocolResult};

/// The wire protocol version this build speaks.
pub const PROTOCOL_VERSION: u16 = 3;

/// Protocol versions this build can talk to. A peer announcing any version
/// outside this set is rejected with a structured [`ProtocolError`].
pub const SUPPORTED_PROTOCOL_VERSIONS: &[u16] = &[PROTOCOL_VERSION];

/// Returns the supported versions as a display string for error messages.
pub const fn supported_versions() -> &'static str {
    "3"
}

/// Validates an announced protocol version.
pub const fn check_version(version: u16) -> ProtocolResult<()> {
    let mut index = 0;
    while index < SUPPORTED_PROTOCOL_VERSIONS.len() {
        if SUPPORTED_PROTOCOL_VERSIONS[index] == version {
            return Ok(());
        }
        index += 1;
    }
    Err(ProtocolError::VersionMismatch {
        peer: version,
        supported: supported_versions(),
    })
}

/// Information shared by both sides when a connection is established.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    /// Stable device identifier (hex-encoded SHA-256 of the identity SPKI).
    pub device_id: String,
    /// Human-readable device name.
    pub name: String,
    /// Operating system family (`windows`, `linux`).
    pub os: String,
    /// CPU architecture.
    pub arch: String,
    /// Agent or application version.
    pub agent_version: String,
    /// Milliseconds since the agent process started.
    pub uptime_ms: u64,
}

impl PeerInfo {
    /// Validate untrusted identity metadata before displaying or persisting it.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid fingerprint or oversized or
    /// control-character-containing display fields.
    pub fn validate(&self) -> ProtocolResult<()> {
        if self.device_id.len() != 64
            || !self.device_id.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(ProtocolError::Malformed(
                "invalid device fingerprint".into(),
            ));
        }
        for (field, value, limit) in [
            ("name", self.name.as_str(), 256),
            ("os", self.os.as_str(), 64),
            ("architecture", self.arch.as_str(), 64),
            ("version", self.agent_version.as_str(), 64),
        ] {
            if value.is_empty() || value.len() > limit || value.chars().any(char::is_control) {
                return Err(ProtocolError::Malformed(format!("invalid peer {field}")));
            }
        }
        Ok(())
    }
}

/// All protocol messages. Encoded with postcard as a length-prefixed frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    /// First message on a control stream: announces version and identity.
    Hello {
        /// Announced protocol version.
        version: u16,
        /// Sender identity (the peer info of the sender).
        peer: PeerInfo,
    },
    /// Acknowledgement of a [`Message::Hello`] with the responder's identity.
    HelloAck {
        /// Announced protocol version.
        version: u16,
        /// Responder identity.
        peer: PeerInfo,
    },
    /// Controller asks to pair with an agent. `nonce` is the controller's
    /// pairing nonce; the short authentication string is derived from both
    /// nonces, both identity fingerprints and the TLS channel binding.
    PairingRequest {
        /// Unique request identifier.
        request_id: String,
        /// Controller pairing nonce (32 random bytes).
        nonce: [u8; 32],
        /// Controller identity.
        peer: PeerInfo,
    },
    /// Agent answers a [`Message::PairingRequest`] with its own nonce.
    PairingOffer {
        /// The request being answered.
        request_id: String,
        /// Agent pairing nonce (32 random bytes).
        nonce: [u8; 32],
    },
    /// Controller user confirmed the short authentication string matches
    /// what the agent displays.
    PairingConfirm {
        /// The request being confirmed.
        request_id: String,
    },
    /// Agent finished pairing: both sides now trust each other.
    PairingApproved {
        /// The request that was approved.
        request_id: String,
        /// Approved device identifier (the agent's).
        device_id: String,
    },
    /// Agent rejected a pairing request (expired, rate-limited, denied).
    PairingRejected {
        /// The rejected request.
        request_id: String,
        /// Human-readable reason, no secrets.
        reason: String,
    },
    /// Controller liveness probe.
    Heartbeat {
        /// Sender clock value in milliseconds, echoed back by the peer.
        sent_ms: u64,
    },
    /// Agent response to a [`Message::Heartbeat`].
    HeartbeatAck {
        /// Echoed sender clock value.
        sent_ms: u64,
        /// Agent uptime in milliseconds.
        uptime_ms: u64,
    },
    /// Controller requests full device information.
    DeviceInfoRequest,
    /// Agent response to a [`Message::DeviceInfoRequest`].
    DeviceInfo {
        /// The agent's identity.
        peer: PeerInfo,
        /// Real hostname of the agent machine.
        hostname: String,
    },
    /// Either side is closing the connection gracefully.
    Goodbye {
        /// Human-readable reason, no secrets.
        reason: String,
    },
    /// Structured error notification.
    Error {
        /// Machine-readable error code (see [`crate::ProtocolError::code`]).
        code: String,
        /// Human-readable message, no secrets.
        message: String,
    },
    /// Begin an independently authorized management operation.
    ManagementRequest { request: crate::management::Request },
    /// Result of a management operation.
    ManagementResponse {
        response: crate::management::Response,
    },
    /// A bounded line sent to a running remote shell.
    TerminalInput { data: String },
    /// A bounded block of shell output.
    TerminalOutput { data: String },
    /// End a remote shell.
    TerminalClose,
    /// Resize an interactive terminal in character cells.
    TerminalResize { rows: u16, cols: u16 },
    /// Raw terminal bytes preserve UTF-8 boundaries and ANSI sequences.
    TerminalOutputBytes { data: Vec<u8> },
    /// Redeem a host-issued, single-use invitation over the authenticated TLS connection.
    PairingInvitation { request_id: String, token: [u8; 32] },
    /// Ask a paired desktop host for screens explicitly shared with this controller.
    DesktopCatalogRequest,
    /// Optional desktop capability. Older peers may close the connection on this request.
    DesktopCatalog { screens: Vec<DesktopScreen> },
}

/// A publicly displayable screen endpoint, returned only to an authorized controller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopScreen {
    pub label: String,
    pub port: u16,
}

impl Message {
    /// A short machine-readable kind name for logs and status details.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "hello",
            Self::HelloAck { .. } => "hello_ack",
            Self::PairingRequest { .. } => "pairing_request",
            Self::PairingOffer { .. } => "pairing_offer",
            Self::PairingConfirm { .. } => "pairing_confirm",
            Self::PairingApproved { .. } => "pairing_approved",
            Self::PairingRejected { .. } => "pairing_rejected",
            Self::Heartbeat { .. } => "heartbeat",
            Self::HeartbeatAck { .. } => "heartbeat_ack",
            Self::DeviceInfoRequest => "device_info_request",
            Self::DeviceInfo { .. } => "device_info",
            Self::Goodbye { .. } => "goodbye",
            Self::Error { .. } => "error",
            Self::ManagementRequest { .. } => "management_request",
            Self::ManagementResponse { .. } => "management_response",
            Self::TerminalInput { .. } => "terminal_input",
            Self::TerminalOutput { .. } => "terminal_output",
            Self::TerminalClose => "terminal_close",
            Self::TerminalResize { .. } => "terminal_resize",
            Self::TerminalOutputBytes { .. } => "terminal_output_bytes",
            Self::PairingInvitation { .. } => "pairing_invitation",
            Self::DesktopCatalogRequest => "desktop_catalog_request",
            Self::DesktopCatalog { .. } => "desktop_catalog",
        }
    }

    /// Builds an [`Message::Error`] from a [`ProtocolError`].
    #[must_use]
    pub fn from_error(error: &ProtocolError) -> Self {
        Self::Error {
            code: error.code().to_owned(),
            message: error.to_string(),
        }
    }
}
