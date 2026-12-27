//! The discovered-device registry.
//!
//! Pure in-memory state: mDNS events update it, the controller reads it.
//! Entries are de-duplicated by device identifier and expire when they go
//! stale. Advertised information is *untrusted* — it is only a claim about
//! the peer until the device authenticates on a relay connection.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Bound the number of untrusted advertisements retained and device tasks spawned.
pub const MAX_DISCOVERED_DEVICES: usize = 256;

/// Current unix time in milliseconds.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_millis() as u64
}

/// Tunable limits for the discovery registry.
#[derive(Debug, Clone)]
pub struct RegistryConfig {
    /// Entries not refreshed for longer than this are considered stale.
    ///
    /// mDNS itself removes dead services (goodbye packets, TTL expiry), so
    /// this is a backstop for missed events rather than the primary
    /// liveness mechanism.
    pub stale_after: std::time::Duration,
}

impl Default for RegistryConfig {
    fn default() -> Self {
        Self {
            stale_after: std::time::Duration::from_secs(900),
        }
    }
}

/// A device seen on the local network through mDNS.
///
/// Every field is an *untrusted claim* made by the peer: the device
/// identifier, name, OS and endpoint are only confirmed once the device
/// completes an authenticated relay connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    /// Device identifier claimed by the peer (hex SHA-256 of its SPKI).
    pub device_id: String,
    /// Human-readable device name claimed by the peer.
    pub name: String,
    /// Operating system family claimed by the peer.
    pub os: String,
    /// CPU architecture claimed by the peer.
    pub arch: String,
    /// Protocol version claimed by the peer.
    pub protocol_version: u16,
    /// Agent version claimed by the peer.
    pub agent_version: String,
    /// Network endpoint (`ip:port`) of the agent.
    pub endpoint: String,
    /// mDNS service instance full name (used for removal matching).
    pub fullname: String,
    /// When the registry last heard from this device, unix milliseconds.
    pub last_seen_ms: u64,
}

/// A thread-safe registry of discovered devices.
pub struct DiscoveryRegistry {
    config: RegistryConfig,
    inner: Mutex<HashMap<String, DiscoveredDevice>>,
}

impl DiscoveryRegistry {
    /// Creates an empty registry with the given configuration.
    #[must_use]
    pub fn new(config: RegistryConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// Creates an empty registry with the default configuration.
    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(RegistryConfig::default())
    }

    /// Records an announcement, de-duplicating by device identifier.
    ///
    /// Re-announcements of a known device refresh the stored claim and the
    /// last-seen timestamp; a changed endpoint is adopted. New entries are
    /// dropped when the registry is full after removing stale entries.
    pub fn update(&self, device: DiscoveredDevice) {
        let mut inner = self.lock();
        if inner.len() >= MAX_DISCOVERED_DEVICES && !inner.contains_key(&device.device_id) {
            let now = now_ms();
            inner.retain(|_, entry| !self.is_stale(entry, now));
            if inner.len() >= MAX_DISCOVERED_DEVICES {
                return;
            }
        }
        inner.insert(device.device_id.clone(), device);
    }

    /// Removes the device with the given identifier. Returns it if present.
    pub fn remove(&self, device_id: &str) -> Option<DiscoveredDevice> {
        self.lock().remove(device_id)
    }

    /// Removes the device whose mDNS instance full name matches.
    ///
    /// Used for `ServiceRemoved` events, which carry the instance name
    /// rather than the (untrusted) device identifier.
    pub fn remove_by_fullname(&self, fullname: &str) -> Option<DiscoveredDevice> {
        let mut inner = self.lock();
        let matching = inner
            .values()
            .find(|device| device.fullname == fullname)
            .map(|device| device.device_id.clone());
        matching.and_then(|device_id| inner.remove(&device_id))
    }

    /// Returns a clone of the given device, if present and not stale.
    #[must_use]
    pub fn get(&self, device_id: &str) -> Option<DiscoveredDevice> {
        let now = now_ms();
        let inner = self.lock();
        inner
            .get(device_id)
            .filter(|device| !self.is_stale(device, now))
            .cloned()
    }

    /// All non-stale devices, sorted by name then device identifier.
    #[must_use]
    pub fn list(&self) -> Vec<DiscoveredDevice> {
        let now = now_ms();
        let mut devices: Vec<DiscoveredDevice> = self
            .lock()
            .values()
            .filter(|device| !self.is_stale(device, now))
            .cloned()
            .collect();
        devices.sort_by(|left, right| {
            (&left.name, &left.device_id).cmp(&(&right.name, &right.device_id))
        });
        devices
    }

    /// Number of non-stale devices.
    #[must_use]
    pub fn len(&self) -> usize {
        let now = now_ms();
        self.lock()
            .values()
            .filter(|device| !self.is_stale(device, now))
            .count()
    }

    /// Whether the registry holds no non-stale devices.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops stale entries from memory. Returns how many were removed.
    pub fn sweep_expired(&self) -> usize {
        let now = now_ms();
        let mut inner = self.lock();
        let before = inner.len();
        inner.retain(|_, device| !self.is_stale(device, now));
        before - inner.len()
    }

    fn is_stale(&self, device: &DiscoveredDevice, now: u64) -> bool {
        now.saturating_sub(device.last_seen_ms) > self.config.stale_after.as_millis() as u64
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, DiscoveredDevice>> {
        // Poisoning only happens on a panic while holding the lock; the
        // registry holds plain data, so recovery is safe.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> DiscoveredDevice {
        DiscoveredDevice {
            device_id: id.to_owned(),
            name: name.to_owned(),
            os: "linux".to_owned(),
            arch: "x86_64".to_owned(),
            protocol_version: 1,
            agent_version: "0.1.0".to_owned(),
            endpoint: "192.168.1.10:4242".to_owned(),
            fullname: format!("{name}._relay._udp.local."),
            last_seen_ms: now_ms(),
        }
    }

    #[test]
    fn update_deduplicates_by_device_id() {
        let registry = DiscoveryRegistry::with_defaults();

        let mut first = device("aaa", "one");
        first.endpoint = "192.168.1.10:4242".to_owned();
        registry.update(first.clone());

        // Same device re-announcing from a new endpoint: one entry, new
        // endpoint, refreshed timestamp.
        let mut second = device("aaa", "one");
        second.endpoint = "192.168.1.99:4242".to_owned();
        second.last_seen_ms = first.last_seen_ms + 5_000;
        registry.update(second);

        assert_eq!(registry.len(), 1);
        let stored = registry.get("aaa").expect("get");
        assert_eq!(stored.endpoint, "192.168.1.99:4242");
        assert_eq!(stored.last_seen_ms, first.last_seen_ms + 5_000);
    }

    #[test]
    fn list_is_sorted_and_complete() {
        let registry = DiscoveryRegistry::with_defaults();
        registry.update(device("bbb", "zeta"));
        registry.update(device("aaa", "alpha"));
        registry.update(device("ccc", "alpha"));

        let list = registry.list();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "alpha");
        assert_eq!(list[0].device_id, "aaa");
        assert_eq!(list[1].device_id, "ccc");
        assert_eq!(list[2].name, "zeta");
    }

    #[test]
    fn removal_by_fullname_and_id() {
        let registry = DiscoveryRegistry::with_defaults();
        let device_one = device("aaa", "one");
        registry.update(device_one.clone());
        registry.update(device("bbb", "two"));

        let removed = registry.remove_by_fullname(&device_one.fullname);
        assert_eq!(removed.expect("removed").device_id, "aaa");
        assert_eq!(registry.len(), 1);

        // Removing an unknown fullname is a no-op.
        assert!(
            registry
                .remove_by_fullname("ghost._relay._udp.local.")
                .is_none()
        );
        assert!(registry.remove("nope").is_none());
    }

    #[test]
    fn stale_entries_are_filtered_and_swept() {
        let registry = DiscoveryRegistry::new(RegistryConfig {
            stale_after: std::time::Duration::from_secs(60),
        });

        let mut stale = device("aaa", "old");
        stale.last_seen_ms = now_ms() - 120_000;
        registry.update(stale);
        registry.update(device("bbb", "fresh"));

        assert_eq!(registry.len(), 1);
        assert!(registry.get("aaa").is_none());
        assert!(registry.get("bbb").is_some());

        assert_eq!(registry.sweep_expired(), 1);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn empty_registry_reports_empty() {
        let registry = DiscoveryRegistry::with_defaults();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert!(registry.list().is_empty());
        registry.sweep_expired();
    }

    #[test]
    fn limits_untrusted_entries_and_reclaims_stale_slots() {
        let registry = DiscoveryRegistry::with_defaults();
        for id in 0..MAX_DISCOVERED_DEVICES {
            registry.update(device(&id.to_string(), "device"));
        }
        registry.update(device("extra", "extra"));
        assert_eq!(registry.len(), MAX_DISCOVERED_DEVICES);
        assert!(registry.get("extra").is_none());

        // Existing entries can still refresh while the registry is full.
        registry.update(device("1", "refreshed"));
        assert_eq!(registry.get("1").unwrap().name, "refreshed");
        let mut stale = device("0", "stale");
        stale.last_seen_ms = 0;
        registry.update(stale);
        registry.update(device("extra", "extra"));
        assert!(registry.get("extra").is_some());
        assert_eq!(registry.len(), MAX_DISCOVERED_DEVICES);
    }
}
