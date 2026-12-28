//! The controller runtime: identity, trust, discovery and device tasks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;

use relay_discovery::{DiscoveredDevice, DiscoveryRegistry, DiscoveryService, RegistryConfig};
use relay_identity::{DeviceIdentity, cert_pem_from_der};
use relay_pairing::{TrustStore, TrustedDevice, invitation::Invitation};

use crate::device::{DeviceContext, run_device_task};
use crate::{ConnectionState, ControllerConfig, DeviceCommand, DeviceEvent, DeviceView};

/// How often paired devices are pinged by default.
pub const DEFAULT_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// How long without a heartbeat acknowledgement a device is lost by default.
pub const DEFAULT_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);

/// How often the discovery watcher diffs the registry against live tasks.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);

fn normalize_device_id(value: &str) -> Result<String, std::io::Error> {
    let value: String = value
        .trim()
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect();
    if !(value.len() == 9 && value.bytes().all(|b| b.is_ascii_digit())
        || matches!(value.len(), 12 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(std::io::Error::other(
            "Enter the nine-digit Relay ID or the full fingerprint",
        ));
    }
    Ok(value.to_ascii_lowercase())
}

// Public lookup only. The pairing protocol still validates the full identity.
fn matches_hint(id: &str, hint: &str) -> bool {
    if hint.len() != 9 {
        return id.starts_with(hint);
    }
    id.get(..12)
        .and_then(|prefix| u64::from_str_radix(prefix, 16).ok())
        .is_some_and(|n| format!("{:09}", n % 1_000_000_000) == hint)
}

fn resolve_device_id<'a>(
    hint: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Result<String, std::io::Error> {
    let matches: std::collections::BTreeSet<_> =
        candidates.filter(|id| matches_hint(id, hint)).collect();
    match matches.len() {
        0 => Err(std::io::Error::other(
            "Host not found. Start Relay on the host or enter its IP and port.",
        )),
        1 => Ok((*matches.first().expect("one match")).to_owned()),
        _ => Err(std::io::Error::other(
            "More than one host has this Relay ID. Enter the host IP and port or use its full fingerprint.",
        )),
    }
}

#[cfg(test)]
mod id_tests {
    use super::{normalize_device_id, resolve_device_id};

    #[test]
    fn short_ids_are_normalized_and_ambiguous_ids_are_rejected() {
        let short = normalize_device_id("ABCD-1234-EF56").unwrap();
        assert_eq!(short, "abcd1234ef56");
        let numeric = normalize_device_id("262 104 406").unwrap();
        assert!(super::matches_hint("000000000001", "000000001"));
        assert!(!super::matches_hint("262104406abc", &numeric));
        assert!(normalize_device_id("A23 456 789").is_err());
        let first = format!("{short}{}", "1".repeat(52));
        let second = format!("{short}{}", "2".repeat(52));
        assert_eq!(
            resolve_device_id(&short, [first.as_str(), first.as_str()].into_iter()).unwrap(),
            first
        );
        assert_eq!(
            resolve_device_id(&numeric, [first.as_str()].into_iter()).unwrap(),
            first
        );
        assert!(
            resolve_device_id(&numeric, [first.as_str(), second.as_str()].into_iter()).is_err()
        );
        assert!(resolve_device_id(&short, [first.as_str(), second.as_str()].into_iter()).is_err());
        assert!(resolve_device_id("000000000000", [first.as_str()].into_iter()).is_err());
        assert!(normalize_device_id("ABCD-1234").is_err());
        assert!(normalize_device_id("ABCD-1234-EF5Z").is_err());
        assert_eq!(normalize_device_id(&first.to_uppercase()).unwrap(), first);
    }
}

/// Errors that can occur while starting the controller runtime.
#[derive(Debug, thiserror::Error)]
pub enum ControllerError {
    /// The controller identity could not be loaded or created.
    #[error("identity: {0}")]
    Identity(#[from] relay_identity::IdentityError),
    /// The trust store could not be opened.
    #[error("trust store: {0}")]
    TrustStore(#[from] relay_pairing::TrustStoreError),
    /// mDNS browsing could not start.
    #[error("discovery: {0}")]
    Discovery(#[from] relay_discovery::DiscoveryError),
    /// Filesystem or IO failure.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// A live device task and its command channel.
struct DeviceSlot {
    command_tx: mpsc::Sender<DeviceCommand>,
    task: JoinHandle<()>,
}

/// The controller runtime.
///
/// Starts mDNS browsing, keeps one task per discovered device and exposes
/// the device snapshot, an event subscription and per-device commands.
pub struct ControllerRuntime {
    identity: Arc<DeviceIdentity>,
    trust: Arc<TrustStore>,
    registry: Arc<DiscoveryRegistry>,
    /// Kept alive so the browsing session lives as long as the runtime.
    _browser: Option<DiscoveryService>,
    discovery_error: Option<String>,
    manual: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    views: Arc<Mutex<HashMap<String, DeviceView>>>,
    slots: Arc<Mutex<HashMap<String, DeviceSlot>>>,
    events: broadcast::Sender<DeviceEvent>,
    shutdown_tx: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    config: ControllerConfig,
}

impl ControllerRuntime {
    /// Loads or creates the controller identity, opens the trust store,
    /// starts browsing and spawns the discovery watcher.
    ///
    /// # Errors
    ///
    /// Propagates identity, trust store, discovery and IO failures.
    pub async fn start(config: ControllerConfig) -> Result<Self, ControllerError> {
        let identity = Arc::new(DeviceIdentity::load_or_create(&config.data_dir)?);
        let trust = Arc::new(TrustStore::open(TrustStore::in_directory(
            &config.data_dir,
        ))?);

        let registry = Arc::new(DiscoveryRegistry::new(RegistryConfig {
            stale_after: config.registry_stale_after,
        }));
        let (browser, discovery_error) = match config.discovery_enabled {
            false => (None, None),
            true => match DiscoveryService::browse(Arc::clone(&registry)) {
                Ok(browser) => (Some(browser), None),
                Err(error) => (None, Some(error.to_string())),
            },
        };
        let manual = Arc::new(Mutex::new(HashMap::new()));
        for device in trust.list() {
            if device.manual_endpoint
                && let Some(endpoint) = device.endpoint_hint.clone()
                && endpoint.parse::<std::net::SocketAddr>().is_ok()
            {
                manual.lock().expect("new mutex").insert(
                    device.device_id.clone(),
                    DiscoveredDevice {
                        device_id: device.device_id,
                        name: device.name,
                        os: device.os,
                        arch: "unknown".into(),
                        protocol_version: device.protocol_version,
                        agent_version: "unknown".into(),
                        endpoint,
                        fullname: "saved".into(),
                        last_seen_ms: relay_pairing::current_time_ms(),
                    },
                );
            }
        }

        let (events, _) = broadcast::channel(64);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let views: Arc<Mutex<HashMap<String, DeviceView>>> = Arc::new(Mutex::new(HashMap::new()));
        let slots: Arc<Mutex<HashMap<String, DeviceSlot>>> = Arc::new(Mutex::new(HashMap::new()));

        let context = DeviceContext {
            identity: Arc::clone(&identity),
            trust: Arc::clone(&trust),
            events: events.clone(),
            views: Arc::clone(&views),
            manual: Arc::clone(&manual),
            config: config.clone(),
            started: Instant::now(),
            shutdown: shutdown_rx.clone(),
        };

        let tasks = vec![tokio::spawn(watch_discovery(
            Arc::clone(&registry),
            Arc::clone(&manual),
            Arc::clone(&views),
            Arc::clone(&slots),
            context.clone(),
        ))];

        tracing::info!(
            device_id = %identity.device_id(),
            "relay controller started"
        );

        Ok(Self {
            identity,
            trust,
            registry,
            _browser: browser,
            discovery_error,
            manual,
            views,
            slots,
            events,
            shutdown_tx,
            tasks,
            config,
        })
    }

    /// An unavailable mDNS browser does not prevent connecting by address.
    pub fn discovery_error(&self) -> Option<&str> {
        self.discovery_error.as_deref()
    }

    /// Resolve a direct address through TLS and add its authenticated identity
    /// to the list. This does not grant trust or start pairing.
    pub async fn add_endpoint(
        &self,
        address: std::net::SocketAddr,
    ) -> Result<String, ControllerError> {
        self.add_endpoint_inner(address, true, None).await
    }

    /// Resolve a loopback proxy without persisting its ephemeral address.
    pub async fn add_transient_endpoint(
        &self,
        address: std::net::SocketAddr,
    ) -> Result<String, ControllerError> {
        if !address.ip().is_loopback() {
            return Err(std::io::Error::other("A transient endpoint must be loopback").into());
        }
        self.add_endpoint_inner(address, false, None).await
    }

    /// Begin the existing authenticated comparison flow for a known device ID.
    /// The ID identifies the host; both users still approve the pairing code.
    pub async fn pair_by_id(
        &self,
        value: &str,
        address: Option<std::net::SocketAddr>,
    ) -> Result<String, ControllerError> {
        let hint = normalize_device_id(value)?;
        let id = if let Some(address) = address {
            if address.port() == 0 || address.ip().is_unspecified() {
                return Err(
                    std::io::Error::other("Enter a reachable host address and port").into(),
                );
            }
            self.add_endpoint_inner(address, true, Some(&hint)).await?
        } else {
            let discovered = self.registry.list();
            let manual = self
                .manual
                .lock()
                .map_err(|_| std::io::Error::other("Device list unavailable"))?;
            resolve_device_id(
                &hint,
                discovered
                    .iter()
                    .map(|d| d.device_id.as_str())
                    .chain(manual.keys().map(String::as_str)),
            )?
        };
        if id == self.device_id() || self.trust.contains(&id) {
            return Err(std::io::Error::other(
                "This computer is already trusted or is the local computer",
            )
            .into());
        }
        // The discovery watcher creates the device task on its next tick.
        for _ in 0..40 {
            if self.send(&id, DeviceCommand::Pair) {
                return Ok(id);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(std::io::Error::other("The host is no longer available. Try again.").into())
    }

    /// Redeem a host invitation without requiring a simultaneous host approval.
    /// The invitation's fingerprint is checked before its secret is transmitted.
    pub async fn pair_with_invitation(
        &self,
        value: &str,
        address: Option<std::net::SocketAddr>,
    ) -> Result<String, ControllerError> {
        use relay_transport::{ClientTransport, ConnectMode};
        let invitation = Invitation::parse(value)?;
        let id = invitation.host_id().to_owned();
        if id == self.device_id() || self.trust.contains(&id) {
            return Err(std::io::Error::other(
                "This computer is already trusted or is the local computer",
            )
            .into());
        }
        let manual = self
            .manual
            .lock()
            .map_err(|_| std::io::Error::other("Device list unavailable"))?
            .get(&id)
            .cloned();
        let discovered = self
            .registry
            .list()
            .into_iter()
            .find(|device| device.device_id == id);
        let endpoint = address
            .or_else(|| manual.as_ref().and_then(|device| device.endpoint.parse().ok()))
            .or_else(|| discovered.as_ref().and_then(|device| device.endpoint.parse().ok()))
            .ok_or_else(|| std::io::Error::other("Host not discovered. Enter its IP address and port, or add its internet ticket first."))?;
        if endpoint.port() == 0 || endpoint.ip().is_unspecified() {
            return Err(std::io::Error::other("Enter a reachable host address and port").into());
        }
        let bind = if endpoint.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()
        .expect("literal address");
        let client = ClientTransport::new(bind).map_err(std::io::Error::other)?;
        let mut connection = tokio::time::timeout(
            Duration::from_secs(20),
            client.connect(&self.identity, endpoint, ConnectMode::Pairing),
        )
        .await
        .map_err(std::io::Error::other)?
        .map_err(std::io::Error::other)?;
        if connection.peer_device_id() != id {
            connection.close("Host fingerprint mismatch");
            return Err(std::io::Error::other(
                "The host does not match the invitation fingerprint",
            )
            .into());
        }
        let info = relay_protocol::PeerInfo {
            device_id: self.identity.device_id().into(),
            name: hostname::get()
                .ok()
                .and_then(|name| name.into_string().ok())
                .unwrap_or_else(|| "Relay controller".into()),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            agent_version: env!("CARGO_PKG_VERSION").into(),
            uptime_ms: 0,
        };
        let agent = tokio::time::timeout(Duration::from_secs(5), connection.handshake(info))
            .await
            .map_err(std::io::Error::other)?
            .map_err(std::io::Error::other)?;
        let request_id = format!("{:016x}", rand::random::<u64>());
        connection
            .send(&relay_protocol::Message::PairingInvitation {
                request_id: request_id.clone(),
                token: invitation.token(),
            })
            .await
            .map_err(std::io::Error::other)?;
        let response = tokio::time::timeout(Duration::from_secs(10), connection.recv())
            .await
            .map_err(std::io::Error::other)?
            .map_err(std::io::Error::other)?;
        match response {
            relay_protocol::Message::PairingApproved {
                request_id: reply,
                device_id,
            } if reply == request_id && device_id == id => {}
            relay_protocol::Message::PairingRejected { reason, .. } => {
                return Err(std::io::Error::other(reason).into());
            }
            _ => return Err(std::io::Error::other("Unexpected invitation response").into()),
        }
        let internet = address.is_none()
            && manual
                .as_ref()
                .is_some_and(|device| device.fullname == "internet");
        let manual_endpoint = address.is_some()
            || manual
                .as_ref()
                .is_some_and(|device| device.fullname == "manual");
        self.trust.add(TrustedDevice {
            device_id: id.clone(),
            name: agent.name.clone(),
            os: agent.os.clone(),
            tls_cert_pem: cert_pem_from_der(connection.peer_cert_der()),
            endpoint_hint: (!internet).then(|| endpoint.to_string()),
            manual_endpoint,
            paired_at_ms: relay_pairing::current_time_ms(),
            protocol_version: relay_protocol::PROTOCOL_VERSION,
        })?;
        if address.is_some() {
            self.manual
                .lock()
                .map_err(|_| std::io::Error::other("Device list unavailable"))?
                .insert(
                    id.clone(),
                    DiscoveredDevice {
                        device_id: id.clone(),
                        name: agent.name,
                        os: agent.os,
                        arch: agent.arch,
                        protocol_version: relay_protocol::PROTOCOL_VERSION,
                        agent_version: agent.agent_version,
                        endpoint: endpoint.to_string(),
                        fullname: "manual".into(),
                        last_seen_ms: relay_pairing::current_time_ms(),
                    },
                );
        }
        connection.close("pairing complete");
        self.send(&id, DeviceCommand::Retry);
        Ok(id)
    }

    async fn add_endpoint_inner(
        &self,
        address: std::net::SocketAddr,
        persist: bool,
        expected_id: Option<&str>,
    ) -> Result<String, ControllerError> {
        use relay_transport::{ClientTransport, ConnectMode};
        let bind = if address.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()
        .expect("literal address");
        let client = ClientTransport::new(bind).map_err(std::io::Error::other)?;
        let mut connection = tokio::time::timeout(
            Duration::from_secs(15),
            client.connect(&self.identity, address, ConnectMode::Pairing),
        )
        .await
        .map_err(std::io::Error::other)?
        .map_err(std::io::Error::other)?;
        let id = connection.peer_device_id().to_owned();
        if expected_id.is_some_and(|expected| !matches_hint(&id, expected)) {
            connection.close("Device ID mismatch");
            return Err(
                std::io::Error::other("The host does not match the entered device ID").into(),
            );
        }
        if id == self.device_id() {
            return Err(std::io::Error::other("This address belongs to this computer").into());
        }
        let info = relay_protocol::PeerInfo {
            device_id: self.identity.device_id().into(),
            name: hostname::get()
                .ok()
                .and_then(|n| n.into_string().ok())
                .unwrap_or_else(|| "Relay controller".into()),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            agent_version: env!("CARGO_PKG_VERSION").into(),
            uptime_ms: 0,
        };
        let peer = tokio::time::timeout(Duration::from_secs(5), connection.handshake(info))
            .await
            .map_err(std::io::Error::other)?
            .map_err(std::io::Error::other)?;
        connection.close("address resolved");
        let device = DiscoveredDevice {
            device_id: id.clone(),
            name: peer.name,
            os: peer.os,
            arch: peer.arch,
            protocol_version: relay_protocol::PROTOCOL_VERSION,
            agent_version: peer.agent_version,
            endpoint: address.to_string(),
            fullname: if persist { "manual" } else { "internet" }.into(),
            last_seen_ms: relay_pairing::current_time_ms(),
        };
        if persist {
            self.trust.set_manual_endpoint(&id, address.to_string())?;
        }
        self.manual
            .lock()
            .map_err(|_| std::io::Error::other("Device list unavailable"))?
            .insert(id.clone(), device);
        Ok(id)
    }

    /// Remove local trust before requesting that any active connection stop.
    pub fn forget(&self, id: &str) -> Result<bool, ControllerError> {
        let removed = self.trust.remove(id)?;
        if let Ok(slots) = self.slots.lock()
            && let Some(slot) = slots.get(id)
        {
            let _ = slot.command_tx.try_send(DeviceCommand::Forget);
        }
        if let Ok(mut manual) = self.manual.lock() {
            manual.remove(id);
        }
        Ok(removed)
    }

    /// The controller's persistent identity.
    #[must_use]
    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    /// The controller's stable device identifier.
    #[must_use]
    pub fn device_id(&self) -> &str {
        self.identity.device_id()
    }

    /// The controller's trust store.
    #[must_use]
    pub fn trust_store(&self) -> &TrustStore {
        &self.trust
    }

    /// The runtime configuration in effect.
    #[must_use]
    pub fn config(&self) -> &ControllerConfig {
        &self.config
    }

    /// The discovery registry (for diagnostics and tests).
    #[must_use]
    pub fn registry(&self) -> &DiscoveryRegistry {
        &self.registry
    }

    /// A snapshot of every discovered device, sorted by name.
    #[must_use]
    pub fn devices(&self) -> Vec<DeviceView> {
        let mut devices: Vec<DeviceView> = self
            .views
            .lock()
            .map(|views| views.values().cloned().collect())
            .unwrap_or_default();
        devices.sort_by(|left, right| {
            (&left.name, &left.device_id).cmp(&(&right.name, &right.device_id))
        });
        devices
    }

    /// Subscribes to device events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<DeviceEvent> {
        self.events.subscribe()
    }

    /// Sends a command to one device's state machine. Returns whether the
    /// device is currently managed.
    pub fn send(&self, device_id: &str, command: DeviceCommand) -> bool {
        if command == DeviceCommand::Forget {
            return self.forget(device_id).is_ok_and(|removed| removed);
        }
        let Ok(slots) = self.slots.lock() else {
            return false;
        };
        match slots.get(device_id) {
            Some(slot) => slot.command_tx.try_send(command).is_ok(),
            None => false,
        }
    }

    /// Signals shutdown and waits for the background tasks to finish.
    pub async fn shutdown(mut self) {
        let _ = self.shutdown_tx.send(true);
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
        // Device tasks observe the shutdown signal and exit on their own;
        // give them a moment, then stop them forcefully.
        let mut grace = tokio::time::interval(Duration::from_millis(100));
        for _ in 0..50 {
            grace.tick().await;
            let active = self
                .slots
                .lock()
                .map(|slots| {
                    slots
                        .values()
                        .filter(|slot| !slot.task.is_finished())
                        .count()
                })
                .unwrap_or(0);
            if active == 0 {
                break;
            }
        }
        if let Ok(slots) = self.slots.lock() {
            for slot in slots.values() {
                slot.task.abort();
            }
        }
        tracing::info!("relay controller stopped");
    }
}

/// Diffs the discovery registry against the live device tasks every second:
/// spawns tasks for new devices, removes tasks for gone ones and keeps the
/// shared views' untrusted claims current.
async fn watch_discovery(
    registry: Arc<DiscoveryRegistry>,
    manual: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    views: Arc<Mutex<HashMap<String, DeviceView>>>,
    slots: Arc<Mutex<HashMap<String, DeviceSlot>>>,
    context: DeviceContext,
) {
    let mut shutdown = context.shutdown.clone();
    let mut ticker = tokio::time::interval(WATCH_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => {}
        }

        if let Err(error) = context.trust.refresh() {
            tracing::error!(%error, "cannot refresh trusted devices");
            continue;
        }

        registry.sweep_expired();
        let mut current: HashMap<String, relay_discovery::DiscoveredDevice> = registry
            .list()
            .into_iter()
            .map(|device| (device.device_id.clone(), device))
            .collect();
        if let Ok(manual) = manual.lock() {
            current.extend(
                manual
                    .iter()
                    .map(|(id, device)| (id.clone(), device.clone())),
            );
        }
        for device in context.trust.list() {
            if let Some(discovered) = current.get_mut(&device.device_id) {
                // Advertisements are untrusted. Retain the name and OS from
                // the authenticated pairing for already trusted identities.
                discovered.name = device.name.clone();
                discovered.os = device.os.clone();
            }
            if let Some(endpoint) = device.endpoint_hint.clone()
                && endpoint.parse::<std::net::SocketAddr>().is_ok()
            {
                current
                    .entry(device.device_id.clone())
                    .or_insert(DiscoveredDevice {
                        device_id: device.device_id,
                        name: device.name,
                        os: device.os,
                        arch: "unknown".into(),
                        protocol_version: device.protocol_version,
                        agent_version: "unknown".into(),
                        endpoint,
                        fullname: "saved".into(),
                        last_seen_ms: relay_pairing::current_time_ms(),
                    });
            }
        }

        let mut slots = match slots.lock() {
            Ok(slots) => slots,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut views = match views.lock() {
            Ok(views) => views,
            Err(poisoned) => poisoned.into_inner(),
        };

        // Devices that disappeared: stop their tasks and report removal.
        let gone: Vec<String> = slots
            .keys()
            .filter(|device_id| !current.contains_key(*device_id))
            .cloned()
            .collect();
        for device_id in gone {
            if let Some(slot) = slots.remove(&device_id) {
                slot.task.abort();
            }
            views.remove(&device_id);
            let _ = context.events.send(DeviceEvent::Removed { device_id });
        }

        // New devices: spawn a task and report the addition.
        for (device_id, device) in &current {
            if slots.contains_key(device_id) {
                // Known device: keep the untrusted claims current.
                if let Some(view) = views.get_mut(device_id) {
                    let trusted = context.trust.contains(device_id);
                    let changed = view.trusted != trusted
                        || view.internet != (device.fullname == "internet")
                        || view.name != device.name
                        || view.endpoint != device.endpoint
                        || view.os != device.os
                        || view.arch != device.arch
                        || view.agent_version != device.agent_version;
                    if changed {
                        tracing::debug!(
                            device_id,
                            old_endpoint = %view.endpoint,
                            new_endpoint = %device.endpoint,
                            "watcher: refreshing device claims"
                        );
                        view.name = device.name.clone();
                        view.trusted = trusted;
                        view.internet = device.fullname == "internet";
                        view.endpoint = device.endpoint.clone();
                        view.os = device.os.clone();
                        view.arch = device.arch.clone();
                        view.agent_version = device.agent_version.clone();
                        let _ = context.events.send(DeviceEvent::Updated {
                            device: view.clone(),
                        });
                    }
                }
                continue;
            }

            let trusted = context.trust.contains(device_id);
            let view = DeviceView {
                internet: device.fullname == "internet",
                device_id: device_id.clone(),
                name: device.name.clone(),
                os: device.os.clone(),
                arch: device.arch.clone(),
                agent_version: device.agent_version.clone(),
                endpoint: device.endpoint.clone(),
                trusted,
                state: ConnectionState::Discovered,
                pairing_code: None,
                detail: None,
            };
            views.insert(device_id.clone(), view.clone());

            let (command_tx, command_rx) = mpsc::channel(8);
            let task = tokio::spawn(run_device_task(device.clone(), context.clone(), command_rx));
            slots.insert(device_id.clone(), DeviceSlot { command_tx, task });
            let _ = context.events.send(DeviceEvent::Added { device: view });
        }
    }
    tracing::debug!("discovery watcher stopped");
}
