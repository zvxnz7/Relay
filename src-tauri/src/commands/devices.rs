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

use std::sync::Arc;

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
    host: Mutex<Option<AgentRuntime>>,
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
                    host: Mutex::new(None),
                }
            }
            Err(error) => {
                tracing::error!(%error, "relay controller failed to start");
                DevicesState {
                    runtime: None,
                    startup_error: Some(error.to_string()),
                    host: Mutex::new(None),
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
    let (active, address, discovery_error, pending) = if let Some(host) = host.as_ref() {
        host.pairing_registry().poll().map_err(controller_error)?;
        let pending = host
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
            true,
            Some(host.local_addr().to_string()),
            host.discovery_error().map(str::to_owned),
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
    address: Option<String>,
) -> Result<()> {
    let mut host = state.host.lock().await;
    if host.is_some() {
        return Err(controller_error("The host is already running"));
    }
    let mut config = AgentConfig::default();
    if let Some(address) = address {
        config.bind_addr = address.parse().map_err(controller_error)?;
        if config.bind_addr.port() == 0 {
            return Err(controller_error("The host port must be nonzero"));
        }
    }
    *host = Some(
        AgentRuntime::start(config)
            .await
            .map_err(controller_error)?,
    );
    Ok(())
}

#[tauri::command]
pub async fn host_stop(state: tauri::State<'_, DevicesState>) -> Result<()> {
    let mut host = state.host.lock().await;
    if let Some(runtime) = host.take() {
        runtime.shutdown().await;
    }
    Ok(())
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
    if let Some(runtime) = host.as_ref() {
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
    fn commands_without_a_runtime_report_the_startup_error() {
        let state = DevicesState {
            runtime: None,
            startup_error: Some("identity: boom".into()),
            host: Mutex::new(None),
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
            host: Mutex::new(None),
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
