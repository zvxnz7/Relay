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

use relay_controller::{ControllerConfig, ControllerRuntime, DeviceCommand, DeviceView};
use tauri::{Emitter, Manager};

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
                }
            }
            Err(error) => {
                tracing::error!(%error, "relay controller failed to start");
                DevicesState {
                    runtime: None,
                    startup_error: Some(error.to_string()),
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
    send(&state, &device_id, DeviceCommand::Forget)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_without_a_runtime_report_the_startup_error() {
        let state = DevicesState {
            runtime: None,
            startup_error: Some("identity: boom".into()),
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
