//! The controller runtime: identity, trust, discovery and device tasks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;

use relay_discovery::{DiscoveryRegistry, DiscoveryService, RegistryConfig};
use relay_identity::DeviceIdentity;
use relay_pairing::TrustStore;

use crate::device::{DeviceContext, run_device_task};
use crate::{ConnectionState, ControllerConfig, DeviceCommand, DeviceEvent, DeviceView};

/// How often paired devices are pinged by default.
pub const DEFAULT_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// How long without a heartbeat acknowledgement a device is lost by default.
pub const DEFAULT_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(45);

/// How often the discovery watcher diffs the registry against live tasks.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);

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
    _browser: DiscoveryService,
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
        std::fs::create_dir_all(&config.data_dir)?;
        let identity = Arc::new(DeviceIdentity::load_or_create(&config.data_dir)?);
        let trust = Arc::new(TrustStore::open(TrustStore::in_directory(
            &config.data_dir,
        ))?);

        let registry = Arc::new(DiscoveryRegistry::new(RegistryConfig {
            stale_after: config.registry_stale_after,
        }));
        let browser = DiscoveryService::browse(Arc::clone(&registry))?;

        let (events, _) = broadcast::channel(64);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let views: Arc<Mutex<HashMap<String, DeviceView>>> = Arc::new(Mutex::new(HashMap::new()));
        let slots: Arc<Mutex<HashMap<String, DeviceSlot>>> = Arc::new(Mutex::new(HashMap::new()));

        let context = DeviceContext {
            identity: Arc::clone(&identity),
            trust: Arc::clone(&trust),
            events: events.clone(),
            views: Arc::clone(&views),
            config: config.clone(),
            started: Instant::now(),
            shutdown: shutdown_rx.clone(),
        };

        let tasks = vec![tokio::spawn(watch_discovery(
            Arc::clone(&registry),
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
            views,
            slots,
            events,
            shutdown_tx,
            tasks,
            config,
        })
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

        let current: HashMap<String, relay_discovery::DiscoveredDevice> = registry
            .list()
            .into_iter()
            .map(|device| (device.device_id.clone(), device))
            .collect();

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
                    let changed = view.name != device.name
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
