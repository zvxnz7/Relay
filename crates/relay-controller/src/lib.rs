//! relay-controller — controller-side runtime for Relay.
//!
//! Owns the controller's device identity and trust store, browses for agents
//! over mDNS, and maintains one connection state machine per discovered
//! device:
//!
//! - **Unpaired devices** wait for an explicit pairing command; the pairing
//!   flow verifies the short authentication string on both sides.
//! - **Paired devices** connect with pinned identities, exchange heartbeats
//!   and reconnect with bounded exponential backoff after failures.
//! - **Changed identities** (re-keyed agents) are rejected and surfaced as
//!   a failure that requires re-pairing.
//!
//! Every state change is reported through a [`DeviceEvent`] broadcast and
//! reflected in the [`DeviceView`] snapshot the UI renders.

pub mod device;
pub mod runtime;

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use device::DeviceContext;
pub use runtime::{ControllerRuntime, DEFAULT_HEARTBEAT_INTERVAL, DEFAULT_HEARTBEAT_TIMEOUT};

/// Controller runtime configuration.
#[derive(Debug, Clone)]
pub struct ControllerConfig {
    /// Browse for mDNS advertisements. Direct addresses work without browsing.
    pub discovery_enabled: bool,
    /// Directory holding the controller identity and trust store.
    pub data_dir: std::path::PathBuf,
    /// How often paired devices are pinged.
    pub heartbeat_interval: Duration,
    /// How long without a heartbeat acknowledgement a device is considered
    /// lost.
    pub heartbeat_timeout: Duration,
    /// First reconnect delay after a paired device drops.
    pub reconnect_min: Duration,
    /// Upper bound for the exponential reconnect backoff.
    pub reconnect_max: Duration,
    /// When discovered devices go stale without mDNS removal events.
    pub registry_stale_after: Duration,
}

impl Default for ControllerConfig {
    fn default() -> Self {
        use relay_identity::DataRole;
        use relay_identity::default_data_dir;

        Self {
            discovery_enabled: true,
            data_dir: default_data_dir(DataRole::Controller),
            heartbeat_interval: DEFAULT_HEARTBEAT_INTERVAL,
            heartbeat_timeout: DEFAULT_HEARTBEAT_TIMEOUT,
            reconnect_min: Duration::from_secs(1),
            reconnect_max: Duration::from_secs(60),
            registry_stale_after: Duration::from_secs(900),
        }
    }
}

/// Connection state of a discovered device, as rendered by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// Seen on the network, no connection attempted.
    Discovered,
    /// Establishing an encrypted connection.
    Connecting,
    /// Pairing in progress: waiting for SAS confirmation and agent approval.
    Pairing,
    /// Connected and heartbeating.
    Connected,
    /// Connection lost; reconnecting with bounded exponential backoff.
    Reconnecting,
    /// Last attempt failed terminally (changed identity, rejection, …).
    Failed,
}

/// The UI-facing snapshot of one discovered device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// Stable device identifier (hex SHA-256 of the agent's SPKI).
    pub device_id: String,
    /// Human-readable device name (untrusted claim until connected).
    pub name: String,
    /// Operating system family (untrusted claim until connected).
    pub os: String,
    /// CPU architecture (untrusted claim until connected).
    pub arch: String,
    /// Agent version (untrusted claim until connected).
    pub agent_version: String,
    /// Current network endpoint (`ip:port`).
    pub endpoint: String,
    /// The endpoint is a temporary local proxy for a self-hosted tunnel.
    pub internet: bool,
    /// Whether this device is in the controller's trust store.
    pub trusted: bool,
    /// Current connection state.
    pub state: ConnectionState,
    /// Short authentication string while pairing (both sides must show it).
    pub pairing_code: Option<String>,
    /// Human-readable explanation for failures and transitions.
    pub detail: Option<String>,
}

/// A device-list change, broadcast to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DeviceEvent {
    /// A new device appeared on the network.
    Added {
        /// The device snapshot.
        device: DeviceView,
    },
    /// A device changed state (connected, failed, re-paired, …).
    Updated {
        /// The device snapshot.
        device: DeviceView,
    },
    /// A device disappeared from the network.
    Removed {
        /// The device identifier that disappeared.
        device_id: String,
    },
}

/// A command the UI sends to one device's state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceCommand {
    /// Start (or restart) the pairing flow for an untrusted device.
    Pair,
    /// The user confirmed the short authentication string matches.
    ConfirmPairing,
    /// Abandon the current pairing attempt.
    CancelPairing,
    /// Retry a failed or lost connection immediately.
    Retry,
    /// Disconnect gracefully and return to the discovered state.
    Disconnect,
    /// Revoke trust (if any) and return to the unpaired state.
    Forget,
}
