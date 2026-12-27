//! mDNS advertising (agent side) and browsing (controller side).
//!
//! The agent advertises a `_relay._udp.local.` service carrying untrusted
//! claims about itself (device id, name, OS, arch, versions). The controller
//! browses for that service type and feeds a [`DiscoveryRegistry`].
//!
//! Discovery grants **no trust**: everything announced here is a claim the
//! peer makes about itself, confirmed only later by an authenticated relay
//! connection.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::error::{DiscoveryError, DiscoveryResult};
use crate::registry::{DiscoveredDevice, DiscoveryRegistry};

/// The mDNS service type Relay agents advertise and controllers browse.
pub const SERVICE_TYPE: &str = "_relay._udp.local.";

/// TXT key: device identifier (hex SHA-256 of the identity SPKI).
pub const TXT_DEVICE_ID: &str = "id";
/// TXT key: human-readable device name.
pub const TXT_NAME: &str = "name";
/// TXT key: operating system family.
pub const TXT_OS: &str = "os";
/// TXT key: CPU architecture.
pub const TXT_ARCH: &str = "arch";
/// TXT key: protocol version (decimal).
pub const TXT_PROTOCOL_VERSION: &str = "v";
/// TXT key: agent version.
pub const TXT_AGENT_VERSION: &str = "av";

/// Current unix time in milliseconds.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_millis() as u64
}

/// The untrusted claims a Relay agent announces over mDNS.
#[derive(Debug, Clone)]
pub struct AdvertisedInfo {
    /// Device identifier (hex SHA-256 of the identity SPKI).
    pub device_id: String,
    /// Human-readable device name.
    pub name: String,
    /// Operating system family (`windows`, `linux`).
    pub os: String,
    /// CPU architecture.
    pub arch: String,
    /// Wire protocol version.
    pub protocol_version: u16,
    /// Agent version.
    pub agent_version: String,
}

impl AdvertisedInfo {
    /// Builds the mDNS instance name for this device.
    ///
    /// The name is the sanitized device name plus a short fingerprint so
    /// two devices with the same display name do not collide.
    #[must_use]
    pub fn instance_name(&self) -> String {
        let sanitized: String = self
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = sanitized.trim_matches('-');
        let truncated: String = trimmed.chars().take(40).collect();
        let base = if truncated.is_empty() {
            "relay".to_owned()
        } else {
            truncated
        };
        let fingerprint: String = self.device_id.chars().take(8).collect();
        format!("{base}-{fingerprint}")
    }

    /// The TXT record properties announced with the service.
    #[must_use]
    pub fn txt_properties(&self) -> Vec<(String, String)> {
        let name: String = self.name.chars().take(64).collect();
        vec![
            (TXT_DEVICE_ID.to_owned(), self.device_id.clone()),
            (TXT_NAME.to_owned(), name),
            (TXT_OS.to_owned(), self.os.clone()),
            (TXT_ARCH.to_owned(), self.arch.clone()),
            (
                TXT_PROTOCOL_VERSION.to_owned(),
                self.protocol_version.to_string(),
            ),
            (TXT_AGENT_VERSION.to_owned(), self.agent_version.clone()),
        ]
    }
}

/// Builds a [`DiscoveredDevice`] from a resolved mDNS service, or `None`
/// when the advertisement lacks the required properties.
fn device_from_service_info(info: &ServiceInfo) -> Option<DiscoveredDevice> {
    let device_id = info.get_property_val_str(TXT_DEVICE_ID)?;
    if device_id.len() != 64 || !device_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let device_id = device_id.to_ascii_lowercase();
    if info.get_fullname().len() > 255 || info.get_fullname().chars().any(char::is_control) {
        return None;
    }

    let name = info
        .get_property_val_str(TXT_NAME)
        .filter(|value| !value.is_empty())
        .map_or_else(|| instance_name_hint(info.get_fullname()), str::to_owned);
    let name = bounded_claim(&name, 64, "unknown device");
    let os = bounded_claim(
        info.get_property_val_str(TXT_OS).unwrap_or("unknown"),
        32,
        "unknown",
    );
    let arch = bounded_claim(
        info.get_property_val_str(TXT_ARCH).unwrap_or("unknown"),
        32,
        "unknown",
    );
    let protocol_version = info
        .get_property_val_str(TXT_PROTOCOL_VERSION)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let agent_version = bounded_claim(
        info.get_property_val_str(TXT_AGENT_VERSION)
            .unwrap_or("unknown"),
        64,
        "unknown",
    );

    let endpoint = endpoint_from_addresses(info.get_addresses(), info.get_port())?;

    Some(DiscoveredDevice {
        device_id,
        name,
        os,
        arch,
        protocol_version,
        agent_version,
        endpoint,
        fullname: info.get_fullname().to_owned(),
        last_seen_ms: now_ms(),
    })
}

fn bounded_claim(value: &str, max_chars: usize, fallback: &str) -> String {
    let clean: String = value
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    if clean.trim().is_empty() {
        fallback.to_owned()
    } else {
        clean
    }
}

/// Derives a display hint from an mDNS instance full name.
fn instance_name_hint(fullname: &str) -> String {
    fullname
        .split('.')
        .next()
        .filter(|head| !head.is_empty())
        .unwrap_or("unknown device")
        .to_owned()
}

/// Chooses a stable endpoint string from the announced addresses.
///
/// Prefers sorted IPv4 addresses; falls back to IPv6 in bracket notation.
fn endpoint_from_addresses(addresses: &HashSet<IpAddr>, port: u16) -> Option<String> {
    if port == 0 {
        return None;
    }
    let mut ipv4: Vec<Ipv4Addr> = addresses
        .iter()
        .filter_map(|address| match address {
            IpAddr::V4(v4) if !v4.is_unspecified() && !v4.is_multicast() && !v4.is_broadcast() => {
                Some(*v4)
            }
            IpAddr::V4(_) => None,
            IpAddr::V6(_) => None,
        })
        .collect();
    ipv4.sort();
    if let Some(first) = ipv4.first() {
        return Some(format!("{first}:{port}"));
    }

    let mut ipv6: Vec<IpAddr> = addresses.iter().copied().filter(|address| {
        matches!(address, IpAddr::V6(v6) if !v6.is_unspecified() && !v6.is_multicast() && !v6.is_unicast_link_local())
    }).collect();
    ipv6.sort();
    ipv6.first().map(|ip| format!("[{ip}]:{port}"))
}

/// The best-effort primary non-loopback IPv4 address of this host.
fn primary_local_ipv4() -> Option<IpAddr> {
    let interfaces = if_addrs::get_if_addrs().ok()?;
    interfaces
        .iter()
        .filter(|intf| !intf.is_loopback())
        .find_map(|intf| match intf.ip() {
            IpAddr::V4(v4) if !v4.is_loopback() => Some(IpAddr::V4(v4)),
            _ => None,
        })
}

/// A running mDNS advertisement or browsing session.
///
/// Dropping the service unregisters advertisements and stops the browser.
pub struct DiscoveryService {
    daemon: ServiceDaemon,
    /// Set for browsing sessions; kept alive so the worker thread's channel
    /// stays open.
    _registry: Option<Arc<DiscoveryRegistry>>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// Set for advertising sessions; used to unregister on stop.
    fullname: Option<String>,
    stopping: Arc<AtomicBool>,
}

impl DiscoveryService {
    fn new() -> DiscoveryResult<Self> {
        Ok(Self {
            daemon: ServiceDaemon::new()?,
            _registry: None,
            worker: None,
            fullname: None,
            stopping: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Advertises `info` on port `port` over mDNS (agent side).
    ///
    /// # Errors
    ///
    /// Propagates mDNS daemon errors and rejects unusable host names.
    pub fn advertise(info: &AdvertisedInfo, port: u16) -> DiscoveryResult<Self> {
        Self::new()?.start_advertise(info, port, None)
    }

    /// Advertises a listener bound to one specific interface. Only that
    /// address is announced and only that interface carries mDNS traffic.
    ///
    /// # Errors
    /// Returns an error for an unusable address or mDNS setup failure.
    pub fn advertise_on(info: &AdvertisedInfo, address: SocketAddr) -> DiscoveryResult<Self> {
        if address.port() == 0 || address.ip().is_unspecified() || address.ip().is_multicast() {
            return Err(DiscoveryError::Invalid(
                "invalid mDNS listen address".into(),
            ));
        }
        let service = Self::new()?;
        service.daemon.disable_interface(mdns_sd::IfKind::All)?;
        service
            .daemon
            .enable_interface(mdns_sd::IfKind::Addr(address.ip()))?;
        service.start_advertise(info, address.port(), Some(address.ip()))
    }

    fn start_advertise(
        mut self,
        info: &AdvertisedInfo,
        port: u16,
        address: Option<IpAddr>,
    ) -> DiscoveryResult<Self> {
        // Own the daemon immediately so early errors also shut it down.

        let host_name = hostname::get()
            .map_err(|error| DiscoveryError::Invalid(format!("could not read host name: {error}")))?
            .to_string_lossy()
            .into_owned();
        // mDNS host names live in the `.local.` domain; mdns-sd enforces it.
        let host_name = if host_name.ends_with(".local.") {
            host_name
        } else {
            format!("{host_name}.local.")
        };

        // `enable_addr_auto` keeps the announced addresses in sync with the
        // host's interfaces; this initial value only matters until the first
        // interface event.
        let ip = address
            .or_else(primary_local_ipv4)
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        let properties = info.txt_properties();
        let service_info = ServiceInfo::new(
            SERVICE_TYPE,
            &info.instance_name(),
            &host_name,
            ip.to_string(),
            port,
            &properties[..],
        )?;
        let service_info = if address.is_none() {
            service_info.enable_addr_auto()
        } else {
            service_info
        };
        let fullname = service_info.get_fullname().to_owned();

        self.daemon.register(service_info)?;
        self.fullname = Some(fullname.clone());
        tracing::info!(fullname = %fullname, port, "advertising relay agent over mDNS");

        Ok(self)
    }

    /// Browses for Relay agents and feeds `registry` (controller side).
    ///
    /// A background thread translates mDNS events into registry updates:
    /// resolved services refresh or add entries, removals (goodbye or TTL
    /// expiry) drop them.
    ///
    /// # Errors
    ///
    /// Propagates mDNS daemon errors and thread-spawn failures.
    pub fn browse(registry: Arc<DiscoveryRegistry>) -> DiscoveryResult<Self> {
        Self::new()?.start_browse(registry)
    }

    fn start_browse(mut self, registry: Arc<DiscoveryRegistry>) -> DiscoveryResult<Self> {
        let receiver = self.daemon.browse(SERVICE_TYPE)?;

        let registry_for_worker = Arc::clone(&registry);
        let stopping = Arc::clone(&self.stopping);
        let worker = std::thread::Builder::new()
            .name("relay-mdns-browse".to_owned())
            .spawn(move || {
                while !stopping.load(Ordering::Acquire) {
                    let event = match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok(event) => event,
                        Err(_) if receiver.is_disconnected() => break,
                        Err(_) => continue,
                    };
                    match event {
                        ServiceEvent::ServiceResolved(info) => {
                            if let Some(device) = device_from_service_info(&info) {
                                tracing::debug!(
                                    device_id = %device.device_id,
                                    endpoint = %device.endpoint,
                                    "discovered relay agent over mDNS"
                                );
                                registry_for_worker.update(device);
                            } else {
                                tracing::debug!(
                                    fullname = %info.get_fullname(),
                                    "ignoring relay advertisement without device id"
                                );
                            }
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            if registry_for_worker.remove_by_fullname(&fullname).is_some() {
                                tracing::debug!(fullname = %fullname, "relay agent went away");
                            }
                        }
                        ServiceEvent::SearchStarted(_)
                        | ServiceEvent::SearchStopped(_)
                        | ServiceEvent::ServiceFound(_, _) => {}
                    }
                }
                tracing::debug!("mDNS browse worker stopped");
            })
            .map_err(|error| DiscoveryError::Invalid(format!("mDNS browse thread: {error}")))?;

        self._registry = Some(registry);
        self.worker = Some(worker);
        Ok(self)
    }

    /// Unregisters (agent side), shuts the daemon down and joins the browse
    /// worker (controller side). Dropping the service has the same effect.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for DiscoveryService {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(fullname) = self.fullname.as_ref() {
            match self.daemon.unregister(fullname) {
                Ok(status) => {
                    // Wait briefly for the goodbye packet to be sent.
                    let _ = status.recv_timeout(std::time::Duration::from_secs(2));
                }
                Err(error) => {
                    tracing::warn!(%error, fullname = %fullname, "mDNS unregister failed");
                }
            }
        }
        // The daemon may briefly return Again when its command queue is full.
        for attempt in 0..10 {
            match self.daemon.shutdown() {
                Ok(status) => {
                    if let Err(error) = status.recv_timeout(Duration::from_secs(2)) {
                        tracing::warn!(%error, "mDNS daemon shutdown timed out");
                    }
                    break;
                }
                Err(mdns_sd::Error::Again) if attempt < 9 => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => {
                    tracing::warn!(%error, "mDNS daemon shutdown failed");
                    break;
                }
            }
        }
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::warn!("mDNS browse worker panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> AdvertisedInfo {
        AdvertisedInfo {
            device_id: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2"
                .to_owned(),
            name: "My Test Box".to_owned(),
            os: "linux".to_owned(),
            arch: "x86_64".to_owned(),
            protocol_version: 1,
            agent_version: "0.1.0".to_owned(),
        }
    }

    #[test]
    fn instance_name_is_sanitized_and_unique() {
        let name = info().instance_name();
        assert!(name.starts_with("My-Test-Box-"));
        assert!(name.ends_with("a1b2c3d4"));
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        );

        // Empty names fall back to "relay".
        let mut anonymous = info();
        anonymous.name = "  ".to_owned();
        assert!(anonymous.instance_name().starts_with("relay-"));
    }

    #[test]
    fn endpoint_prefers_sorted_ipv4_and_formats_ipv6() {
        let mut addresses = HashSet::new();
        addresses.insert(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)));
        addresses.insert(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)));
        assert_eq!(
            endpoint_from_addresses(&addresses, 4242).as_deref(),
            Some("192.168.1.10:4242")
        );

        let mut v6_only = HashSet::new();
        v6_only.insert(IpAddr::V6("::1".parse().unwrap()));
        assert_eq!(
            endpoint_from_addresses(&v6_only, 4242).as_deref(),
            Some("[::1]:4242")
        );

        assert!(endpoint_from_addresses(&HashSet::new(), 4242).is_none());

        let unusable = [
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.251",
            "::",
            "ff02::fb",
            "fe80::1",
        ]
        .into_iter()
        .map(|address| address.parse().unwrap())
        .collect();
        assert!(endpoint_from_addresses(&unusable, 4242).is_none());
        assert!(endpoint_from_addresses(&addresses, 0).is_none());
    }

    #[test]
    fn advertisements_require_fingerprints_and_bound_display_claims() {
        let advertisement = |id: &str| {
            let properties = [
                (TXT_DEVICE_ID.to_owned(), id.to_owned()),
                (TXT_NAME.to_owned(), format!("Żółć\n{}", "x".repeat(100))),
            ];
            ServiceInfo::new(
                SERVICE_TYPE,
                "test",
                "test.local.",
                "127.0.0.1",
                4242,
                &properties[..],
            )
            .unwrap()
        };
        assert!(device_from_service_info(&advertisement("invalid")).is_none());
        assert!(device_from_service_info(&advertisement(&"z".repeat(64))).is_none());
        let device = device_from_service_info(&advertisement(&"A".repeat(64))).unwrap();
        assert_eq!(device.device_id, "a".repeat(64));
        assert_eq!(device.name.chars().count(), 64);
        assert!(device.name.starts_with("Żółć"));
        assert!(!device.name.chars().any(char::is_control));
    }

    #[test]
    fn specific_advertisements_reject_unusable_addresses() {
        for address in [
            "0.0.0.0:4242",
            "224.0.0.251:4242",
            "127.0.0.1:0",
            "[::]:4242",
        ] {
            assert!(DiscoveryService::advertise_on(&info(), address.parse().unwrap()).is_err());
        }
    }

    #[test]
    fn specific_advertisement_can_stop_on_loopback() {
        let service =
            DiscoveryService::advertise_on(&info(), "127.0.0.1:4242".parse().unwrap()).unwrap();
        assert!(service.fullname.is_some());
        service.stop();
    }

    #[test]
    fn dropping_browser_stops_worker_and_daemon() {
        // Disable all interfaces before browsing so the test emits no LAN queries.
        let service = DiscoveryService::new().unwrap();
        service
            .daemon
            .disable_interface(mdns_sd::IfKind::All)
            .unwrap();
        let daemon = service.daemon.clone();
        let registry = Arc::new(DiscoveryRegistry::with_defaults());
        let service = service.start_browse(Arc::clone(&registry)).unwrap();
        assert!(Arc::strong_count(&registry) > 1);
        drop(service);
        assert_eq!(Arc::strong_count(&registry), 1);
        let status = daemon
            .status()
            .unwrap()
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(status, mdns_sd::DaemonStatus::Shutdown);
    }
}
