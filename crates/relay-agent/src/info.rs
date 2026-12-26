//! Real system information about the machine an agent runs on.
//!
//! Everything here is read from the actual operating system; nothing is
//! faked. The values feed the mDNS advertisement and the handshake
//! [`PeerInfo`], where they remain *claims* until the peer authenticates.

use std::time::Instant;

use relay_identity::DeviceIdentity;
use relay_protocol::PeerInfo;

/// The agent version baked into this build.
pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Static system information about the agent machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemInfo {
    /// Real hostname of the machine.
    pub hostname: String,
    /// Operating system family (`windows`, `linux`).
    pub os: String,
    /// CPU architecture (`x86_64`, `aarch64`, …).
    pub arch: String,
    /// Agent version.
    pub agent_version: String,
}

impl SystemInfo {
    /// Collects the real system information of this machine.
    #[must_use]
    pub fn collect() -> Self {
        Self {
            hostname: hostname::get()
                .ok()
                .and_then(|name| name.into_string().ok())
                .unwrap_or_else(|| "unknown".to_owned()),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            agent_version: AGENT_VERSION.to_owned(),
        }
    }
}

/// Builds the [`PeerInfo`] this agent announces during handshake.
///
/// `display_name` is the human-readable device name (the hostname by
/// default); `started` is when the agent process started, used for the
/// uptime figure.
#[must_use]
pub fn peer_info(
    identity: &DeviceIdentity,
    system: &SystemInfo,
    display_name: &str,
    started: Instant,
) -> PeerInfo {
    PeerInfo {
        device_id: identity.device_id().to_owned(),
        name: display_name.to_owned(),
        os: system.os.clone(),
        arch: system.arch.clone(),
        agent_version: system.agent_version.clone(),
        uptime_ms: started.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_info_is_real_and_complete() {
        let info = SystemInfo::collect();
        assert!(!info.hostname.is_empty());
        assert!(info.os == "windows" || info.os == "linux");
        assert!(!info.arch.is_empty());
        assert_eq!(info.agent_version, AGENT_VERSION);
    }

    #[test]
    fn peer_info_carries_identity_and_uptime() {
        let identity = DeviceIdentity::generate().expect("identity");
        let system = SystemInfo::collect();
        let started = Instant::now()
            .checked_sub(std::time::Duration::from_secs(5))
            .expect("recent start");

        let info = peer_info(&identity, &system, "test-box", started);
        assert_eq!(info.device_id, identity.device_id());
        assert_eq!(info.name, "test-box");
        assert_eq!(info.os, system.os);
        assert!(info.uptime_ms >= 5_000);
    }
}
