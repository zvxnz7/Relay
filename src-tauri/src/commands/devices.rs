//! Device commands: the Tauri bridge to the [`ControllerRuntime`].
//!
//! The controller runtime is started during [`setup`] (the builder's setup
//! hook) and kept in managed state. Startup failures are recorded in the
//! state and surfaced by every device command, so the UI always sees an
//! explicit error instead of a panic or a silent no-op.
//!
//! Device state changes are broadcast by the runtime and forwarded to the
//! webview as `device-status` events. When the broadcast channel overflows
//! (`Lagged`), a `device-resync` event tells the UI to re-fetch the whole
//! device list so it can never drift out of sync.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use relay_agent::{AgentConfig, AgentRuntime};
use relay_controller::{ControllerConfig, ControllerRuntime, DeviceCommand, DeviceView};
use relay_identity::{DataRole, DeviceIdentity, default_data_dir};
use relay_pairing::{PairingStatus, TrustStore};
use serde::Serialize;
use tauri::{Emitter, Manager};
use tokio::sync::Mutex;

use crate::error::{AppError, Result};

/// Event emitted for every device state change.
pub const DEVICE_STATUS_EVENT: &str = "device-status";

/// Event asking the UI to re-fetch the full device list (after lagged
/// broadcast events were dropped).
pub const DEVICE_RESYNC_EVENT: &str = "device-resync";

/// Managed state for the devices domain.
pub struct DevicesState {
    runtime: Option<Arc<ControllerRuntime>>,
    startup_error: Option<String>,
    pub(crate) host: Mutex<HostState>,
}

/// Tracks an explicitly requested host and retries failed core tasks with a cap.
#[derive(Default)]
pub(crate) struct HostState {
    runtime: Option<AgentRuntime>,
    desired: Option<AgentConfig>,
    error: Option<String>,
    failures: u32,
    retry_at: Option<Instant>,
}

impl HostState {
    pub(crate) fn address(&self) -> Option<String> {
        self.desired
            .as_ref()
            .map(|config| config.bind_addr.to_string())
    }

    pub(crate) fn running_address(&self) -> Option<String> {
        self.runtime
            .as_ref()
            .filter(|runtime| runtime.is_running())
            .map(|runtime| runtime.local_addr().to_string())
    }

    pub(crate) fn pending_ids(&self) -> Vec<String> {
        self.runtime
            .as_ref()
            .filter(|runtime| runtime.is_running())
            .map(|runtime| {
                runtime
                    .pairing_registry()
                    .list()
                    .into_iter()
                    .filter(|request| {
                        request.status == PairingStatus::AwaitingApproval
                            && request.expires_at_ms >= relay_pairing::current_time_ms()
                    })
                    .map(|request| request.request_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn restore(&mut self, address: &str) -> Result<()> {
        let config = match host_config(Some(address.to_owned())) {
            Ok(config) => config,
            Err(error) => {
                self.error = Some(error.to_string());
                return Err(error);
            }
        };
        if self.desired.is_none() {
            self.desired = Some(config);
        }
        Ok(())
    }

    pub(crate) async fn maintain(&mut self) {
        let Some(config) = self.desired.clone() else {
            return;
        };
        if self.runtime.as_ref().is_some_and(AgentRuntime::is_running)
            || self.retry_at.is_some_and(|time| Instant::now() < time)
        {
            return;
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown().await;
        }
        match AgentRuntime::start(config).await {
            Ok(runtime) => {
                self.runtime = Some(runtime);
                self.error = None;
                self.failures = 0;
                self.retry_at = None;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.failures = self.failures.saturating_add(1);
                let delay = 1u64 << self.failures.saturating_sub(1).min(6);
                self.retry_at = Some(Instant::now() + Duration::from_secs(delay.min(60)));
                tracing::warn!(%error, "host recovery failed");
            }
        }
    }

    pub(crate) async fn stop(&mut self) {
        self.desired = None;
        self.error = None;
        self.failures = 0;
        self.retry_at = None;
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown().await;
        }
    }
}

fn host_config(address: Option<String>) -> Result<AgentConfig> {
    let mut config = AgentConfig::default();
    if let Some(address) = address {
        config.bind_addr = address.parse().map_err(controller_error)?;
        if config.bind_addr.port() == 0 {
            return Err(controller_error("The host port must be nonzero"));
        }
    }
    Ok(config)
}

impl DevicesState {
    /// The live runtime, or the reason it never started.
    fn runtime(&self) -> Result<&Arc<ControllerRuntime>> {
        self.runtime.as_ref().ok_or_else(|| {
            AppError::Controller(
                self.startup_error
                    .clone()
                    .unwrap_or_else(|| "controller runtime is not running".into()),
            )
        })
    }
}

/// Starts the controller runtime and wires it into the application.
///
/// Called from the builder's setup hook. The runtime loads or creates the
/// controller identity under the platform config directory, opens the trust
/// store and starts mDNS browsing.
pub fn setup(app: &mut tauri::App) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let state =
        match tauri::async_runtime::block_on(ControllerRuntime::start(ControllerConfig::default()))
        {
            Ok(runtime) => {
                let runtime = Arc::new(runtime);
                forward_device_events(app, Arc::clone(&runtime));
                DevicesState {
                    runtime: Some(runtime),
                    startup_error: None,
                    host: Mutex::new(HostState::default()),
                }
            }
            Err(error) => {
                tracing::error!(%error, "relay controller failed to start");
                DevicesState {
                    runtime: None,
                    startup_error: Some(error.to_string()),
                    host: Mutex::new(HostState::default()),
                }
            }
        };
    app.manage(state);
    Ok(())
}

/// Forwards device events from the runtime to the webview until the app
/// exits.
fn forward_device_events(app: &tauri::App, runtime: Arc<ControllerRuntime>) {
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let mut events = runtime.subscribe();
        loop {
            match events.recv().await {
                Ok(event) => {
                    if handle.emit(DEVICE_STATUS_EVENT, &event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                    tracing::warn!(dropped, "device events lagged; requesting resync");
                    if handle.emit(DEVICE_RESYNC_EVENT, ()).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

/// Lists every device currently discovered on the network.
#[tauri::command]
pub fn devices_list(state: tauri::State<'_, DevicesState>) -> Result<Vec<DeviceView>> {
    Ok(state.runtime()?.devices())
}

/// Sends one command to a device's state machine.
fn send(state: &DevicesState, device_id: &str, command: DeviceCommand) -> Result<()> {
    if state.runtime()?.send(device_id, command) {
        Ok(())
    } else {
        Err(AppError::Controller(format!(
            "device {device_id} is not currently managed"
        )))
    }
}

/// Starts (or restarts) the pairing flow for a device.
#[tauri::command]
pub fn device_pair(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    send(&state, &device_id, DeviceCommand::Pair)
}

/// Confirms that the short authentication string matches on both sides.
#[tauri::command]
pub fn device_confirm(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    send(&state, &device_id, DeviceCommand::ConfirmPairing)
}

/// Abandons the current pairing attempt.
#[tauri::command]
pub fn device_cancel(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    send(&state, &device_id, DeviceCommand::CancelPairing)
}

/// Retries a failed or lost connection immediately.
#[tauri::command]
pub fn device_retry(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    send(&state, &device_id, DeviceCommand::Retry)
}

/// Disconnects gracefully and returns the device to the discovered state.
#[tauri::command]
pub fn device_disconnect(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    send(&state, &device_id, DeviceCommand::Disconnect)
}

/// Revokes trust and returns the device to the unpaired state.
#[tauri::command]
pub fn device_forget(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    state
        .runtime()?
        .forget(&device_id)
        .map_err(controller_error)?;
    Ok(())
}

fn controller_error(error: impl std::fmt::Display) -> AppError {
    AppError::Controller(error.to_string())
}

/// Resolve a reachable IP address without granting trust.
#[tauri::command]
pub async fn devices_add(state: tauri::State<'_, DevicesState>, address: String) -> Result<String> {
    let address = address
        .trim()
        .parse::<std::net::SocketAddr>()
        .map_err(controller_error)?;
    if address.port() == 0 || address.ip().is_unspecified() {
        return Err(controller_error("Enter a reachable IP address and port"));
    }
    let runtime = Arc::clone(state.runtime()?);
    runtime
        .add_endpoint(address)
        .await
        .map_err(controller_error)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    active: bool,
    fingerprint: String,
    address: Option<String>,
    discovery_error: Option<String>,
    controller_id: Option<String>,
    controller_discovery_error: Option<String>,
    host_error: Option<String>,
    pending: Vec<PendingView>,
    trusted: Vec<TrustedView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingView {
    request_id: String,
    controller_id: String,
    controller_name: String,
    code: String,
    expires_at_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedView {
    device_id: String,
    name: String,
    os: String,
}

/// Report actual host state and the local approval queue.
#[tauri::command]
pub async fn host_status(state: tauri::State<'_, DevicesState>) -> Result<HostStatus> {
    let host = state.host.lock().await;
    let directory = default_data_dir(DataRole::Agent);
    let identity = DeviceIdentity::load_or_create(&directory).map_err(controller_error)?;
    let store = TrustStore::open(TrustStore::in_directory(&directory)).map_err(controller_error)?;
    let (active, address, discovery_error, pending) = if let Some(runtime) = host.runtime.as_ref() {
        runtime
            .pairing_registry()
            .poll()
            .map_err(controller_error)?;
        let pending = runtime
            .pairing_registry()
            .list()
            .into_iter()
            .filter(|request| {
                request.status == PairingStatus::AwaitingApproval
                    && request.expires_at_ms >= relay_pairing::current_time_ms()
            })
            .map(|request| PendingView {
                request_id: request.request_id,
                controller_id: request.controller_device_id,
                controller_name: request.controller_name,
                code: request.short_auth_string,
                expires_at_ms: request.expires_at_ms,
            })
            .collect();
        (
            runtime.is_running(),
            Some(runtime.local_addr().to_string()),
            runtime.discovery_error().map(str::to_owned),
            pending,
        )
    } else {
        (false, None, None, Vec::new())
    };
    Ok(HostStatus {
        active,
        fingerprint: identity.device_id().into(),
        address,
        discovery_error,
        controller_id: state
            .runtime
            .as_ref()
            .map(|runtime| runtime.device_id().to_owned()),
        controller_discovery_error: state
            .runtime
            .as_ref()
            .and_then(|runtime| runtime.discovery_error().map(str::to_owned)),
        host_error: host.error.clone(),
        pending,
        trusted: store
            .list()
            .into_iter()
            .map(|device| TrustedView {
                device_id: device.device_id,
                name: device.name,
                os: device.os,
            })
            .collect(),
    })
}

/// Hosting is explicitly started by the local user and lasts until stopped.
#[tauri::command]
pub async fn host_start(
    state: tauri::State<'_, DevicesState>,
    background: tauri::State<'_, super::background::Background>,
    address: Option<String>,
) -> Result<()> {
    let mut host = state.host.lock().await;
    if host.runtime.as_ref().is_some_and(AgentRuntime::is_running) {
        return Err(controller_error("The host is already running"));
    }
    let config = host_config(address)?;
    host.stop().await;
    let runtime = AgentRuntime::start(config.clone())
        .await
        .map_err(controller_error)?;
    host.runtime = Some(runtime);
    host.desired = Some(config);
    if let Err(error) = background.remember_host(host.address()) {
        host.stop().await;
        return Err(error);
    }
    Ok(())
}

#[tauri::command]
pub async fn host_stop(
    state: tauri::State<'_, DevicesState>,
    background: tauri::State<'_, super::background::Background>,
) -> Result<()> {
    let mut host = state.host.lock().await;
    host.stop().await;
    background.remember_host(None)
}

/// The user must compare the displayed code on both machines before approval.
#[tauri::command]
pub async fn host_pair_respond(
    state: tauri::State<'_, DevicesState>,
    request_id: String,
    approve: bool,
) -> Result<()> {
    let host = state.host.lock().await;
    let runtime = host
        .runtime
        .as_ref()
        .ok_or_else(|| controller_error("Start the host first"))?;
    let status = if approve {
        PairingStatus::Approved
    } else {
        PairingStatus::Denied
    };
    runtime
        .pairing_registry()
        .set_status(&request_id, status)
        .map_err(controller_error)
}

/// Revoke an inbound controller's trust. Active desktop sessions observe this change.
#[tauri::command]
pub async fn host_revoke(state: tauri::State<'_, DevicesState>, device_id: String) -> Result<()> {
    let host = state.host.lock().await;
    if let Some(runtime) = host.runtime.as_ref() {
        runtime
            .trust_store()
            .remove(&device_id)
            .map_err(controller_error)?;
    } else {
        let directory = default_data_dir(DataRole::Agent);
        let store =
            TrustStore::open(TrustStore::in_directory(&directory)).map_err(controller_error)?;
        store.remove(&device_id).map_err(controller_error)?;
    }
    let directory = default_data_dir(DataRole::Agent);
    let trust = TrustStore::open(TrustStore::in_directory(&directory)).map_err(controller_error)?;
    relay_agent::management::GrantStore::new(directory)
        .set(&trust, &device_id, Default::default())
        .map_err(controller_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_addresses_require_a_nonzero_port() {
        assert!(host_config(Some("127.0.0.1:0".into())).is_err());
        assert!(host_config(Some("not-an-address".into())).is_err());
        assert_eq!(
            host_config(Some("127.0.0.1:51820".into()))
                .unwrap()
                .bind_addr
                .port(),
            51820
        );
        let mut host = HostState::default();
        assert!(host.restore("invalid").is_err());
        assert!(host.error.is_some());
        assert!(host.address().is_none());
    }

    #[tokio::test]
    async fn failed_host_recovery_is_bounded_and_can_be_cancelled() {
        let directory = tempfile::tempdir().unwrap();
        let occupied = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut host = HostState {
            desired: Some(AgentConfig {
                data_dir: directory.path().to_owned(),
                bind_addr: occupied.local_addr().unwrap(),
                ..Default::default()
            }),
            ..Default::default()
        };
        host.maintain().await;
        assert!(host.error.is_some());
        assert_eq!(host.failures, 1);
        assert!(host.retry_at.is_some());
        host.maintain().await;
        assert_eq!(host.failures, 1);
        host.stop().await;
        assert!(host.address().is_none());
        assert!(host.error.is_none());
    }

    #[test]
    fn commands_without_a_runtime_report_the_startup_error() {
        let state = DevicesState {
            runtime: None,
            startup_error: Some("identity: boom".into()),
            host: Mutex::new(HostState::default()),
        };

        let error = send(&state, "abc123", DeviceCommand::Pair).expect_err("no runtime");
        let json = serde_json::to_value(&error).expect("serialise AppError");
        assert_eq!(json["kind"], "controller");
        assert!(
            json["message"]
                .as_str()
                .is_some_and(|message| message.contains("identity: boom"))
        );
    }

    #[test]
    fn commands_without_a_runtime_or_reason_report_unavailable() {
        let state = DevicesState {
            runtime: None,
            startup_error: None,
            host: Mutex::new(HostState::default()),
        };

        let Err(error) = state.runtime() else {
            panic!("expected missing runtime")
        };
        assert_eq!(
            error.to_string(),
            "controller error: controller runtime is not running"
        );
    }
}
