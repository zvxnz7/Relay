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
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use relay_agent::{AgentConfig, AgentRuntime};
use relay_connectivity::{Hosted, InternetConfig, Tunnel};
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
    tunnels: Mutex<HashMap<String, Tunnel>>,
}

impl DevicesState {
    /// Resolve a paired device's latest discovered address. TLS pinning still
    /// verifies the device before any desktop data is exchanged.
    pub(crate) fn current_lan_address(&self, peer: &str) -> Option<std::net::SocketAddr> {
        self.runtime()
            .ok()?
            .devices()
            .into_iter()
            .find(|device| device.device_id == peer && device.trusted && !device.internet)?
            .endpoint
            .parse()
            .ok()
    }
}
/// Tracks an explicitly requested host and retries failed core tasks with a cap.
#[derive(Default)]
pub(crate) struct HostState {
    runtime: Option<AgentRuntime>,
    desired: Option<AgentConfig>,
    error: Option<String>,
    failures: u32,
    retry_at: Option<Instant>,
    hosted: Option<Hosted>,
    relay_url: Option<String>,
    relay_token: Option<String>,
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
        self.hosted.take();
        match start_runtime(
            config,
            self.relay_url.as_deref(),
            self.relay_token.as_deref(),
        )
        .await
        {
            Ok((runtime, hosted)) => {
                self.runtime = Some(runtime);
                self.hosted = hosted;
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
        self.hosted.take();
        self.relay_url = None;
        self.relay_token = None;
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown().await;
        }
    }
}

async fn start_runtime(
    config: AgentConfig,
    relay: Option<&str>,
    token: Option<&str>,
) -> Result<(AgentRuntime, Option<Hosted>)> {
    if relay.is_some()
        && (!config.bind_addr.is_ipv4()
            || !(config.bind_addr.ip().is_unspecified() || config.bind_addr.ip().is_loopback()))
    {
        return Err(controller_error(
            "Internet hosting requires a wildcard or loopback IPv4 listen address",
        ));
    }
    let data_dir = config.data_dir.clone();
    let runtime = AgentRuntime::start(config)
        .await
        .map_err(controller_error)?;
    let hosted = if let Some(url) = relay {
        let local = std::net::SocketAddr::from(([127, 0, 0, 1], runtime.local_addr().port()));
        match Hosted::start(url, token, local, Some(&data_dir)).await {
            Ok(hosted) => Some(hosted),
            Err(error) => {
                runtime.shutdown().await;
                return Err(controller_error(error));
            }
        }
    } else {
        None
    };
    Ok((runtime, hosted))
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
                    tunnels: Mutex::new(HashMap::new()),
                }
            }
            Err(error) => {
                tracing::error!(%error, "relay controller failed to start");
                DevicesState {
                    runtime: None,
                    startup_error: Some(error.to_string()),
                    host: Mutex::new(HostState::default()),
                    tunnels: Mutex::new(HashMap::new()),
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
pub async fn devices_list(state: tauri::State<'_, DevicesState>) -> Result<Vec<DeviceView>> {
    let mut devices = state.runtime()?.devices();
    // Agent and controller use different identities on the same PC.
    if let Some(local) = state.host.lock().await.runtime.as_ref() {
        devices.retain(|device| device.device_id != local.device_id());
    }
    Ok(devices)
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
pub async fn device_forget(
    state: tauri::State<'_, DevicesState>,
    connections: tauri::State<'_, super::connections::Connections>,
    device_id: String,
) -> Result<()> {
    state
        .runtime()?
        .forget(&device_id)
        .map_err(controller_error)?;
    state.tunnels.lock().await.remove(&device_id);
    connections.forget_controller(&device_id)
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

/// Pair a known host ID using the normal authenticated comparison flow.
#[tauri::command]
pub async fn devices_pair_id(
    state: tauri::State<'_, DevicesState>,
    device_id: String,
    address: Option<String>,
) -> Result<String> {
    let address = address
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().parse::<std::net::SocketAddr>())
        .transpose()
        .map_err(controller_error)?;
    state
        .runtime()?
        .pair_by_id(&device_id, address)
        .await
        .map_err(controller_error)
}

/// Pair using a host-issued invitation. Discovery supplies the address when possible.
#[tauri::command]
pub async fn devices_pair_invitation(
    state: tauri::State<'_, DevicesState>,
    invitation: String,
    address: Option<String>,
) -> Result<String> {
    let address = address
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().parse::<std::net::SocketAddr>())
        .transpose()
        .map_err(controller_error)?;
    let runtime = Arc::clone(state.runtime()?);
    runtime
        .pair_with_invitation(&invitation, address)
        .await
        .map_err(controller_error)
}

/// Issue a single-use invitation on this computer, replacing any previous one.
#[tauri::command]
pub fn host_invitation_create() -> Result<(String, u64)> {
    let directory = default_data_dir(DataRole::Agent);
    let identity = DeviceIdentity::load_or_create(&directory).map_err(controller_error)?;
    relay_pairing::invitation::InvitationStore::new(&directory)
        .issue(identity.device_id())
        .map_err(controller_error)
}

/// Invalidate an unused invitation on this computer.
#[tauri::command]
pub fn host_invitation_revoke() -> Result<()> {
    relay_pairing::invitation::InvitationStore::new(&default_data_dir(DataRole::Agent))
        .revoke()
        .map_err(controller_error)
}

/// Resolve an opt-in self-hosted tunnel. Pairing still uses the normal
/// end-to-end TLS handshake and comparison code.
#[tauri::command]
pub async fn devices_add_internet(
    state: tauri::State<'_, DevicesState>,
    config: InternetConfig,
) -> Result<String> {
    let runtime = Arc::clone(state.runtime()?);
    let mut tunnels = state.tunnels.lock().await;
    if tunnels.len() >= 16 {
        return Err(controller_error(
            "Close Relay to clear the limit of 16 internet tunnels",
        ));
    }
    let tunnel = Tunnel::connect_dynamic(&config)
        .await
        .map_err(controller_error)?;
    let id = runtime
        .add_transient_endpoint(tunnel.address())
        .await
        .map_err(controller_error)?;
    tunnels.insert(id.clone(), tunnel);
    Ok(id)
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
    internet_ticket: Option<String>,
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
    unattended: bool,
}

/// Report actual host state and the local approval queue.
#[tauri::command]
pub async fn host_status(
    state: tauri::State<'_, DevicesState>,
    connections: tauri::State<'_, super::connections::Connections>,
) -> Result<HostStatus> {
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
        internet_ticket: host
            .hosted
            .as_ref()
            .map(|hosted| hosted.ticket().to_owned()),
        pending,
        trusted: store
            .list()
            .into_iter()
            .map(|device| {
                let unattended = connections.has_host(&device.device_id)?;
                Ok(TrustedView {
                    device_id: device.device_id,
                    name: device.name,
                    os: device.os,
                    unattended,
                })
            })
            .collect::<Result<Vec<_>>>()?,
    })
}

/// A local user explicitly authorizes this paired controller for every current
/// screen. No new controller receives access through this command.
#[tauri::command]
pub async fn unattended_enable(
    state: tauri::State<'_, DevicesState>,
    connections: tauri::State<'_, super::connections::Connections>,
    sessions: tauri::State<'_, super::session::Session>,
    peer: String,
) -> Result<()> {
    let address: std::net::SocketAddr = state
        .host
        .lock()
        .await
        .running_address()
        .ok_or_else(|| controller_error("Start the pairing service first"))?
        .parse()
        .map_err(controller_error)?;
    let trust = TrustStore::open(TrustStore::in_directory(&default_data_dir(DataRole::Agent)))
        .map_err(controller_error)?;
    if !trust.contains(&peer) {
        return Err(controller_error(
            "Pair this controller before granting unattended access",
        ));
    }
    if connections.has_any_host()? {
        return Err(controller_error(
            "Revoke existing shared access before enabling unattended access",
        ));
    }
    if !relay_input::platform::capabilities()
        .iter()
        .any(|c| c.injection)
    {
        return Err(controller_error(
            "This host cannot inject keyboard and mouse input on its current desktop",
        ));
    }
    let mut displays = relay_media::enumerate_displays().map_err(controller_error)?;
    displays.sort_by_key(|d| {
        (
            d.bounds.x != 0 || d.bounds.y != 0,
            d.bounds.x,
            d.bounds.y,
            d.id.0.clone(),
        )
    });
    if displays.is_empty() || displays.len() > 16 {
        return Err(controller_error(
            "Unattended access requires between 1 and 16 displays",
        ));
    }
    let mut sockets = Vec::new();
    let mut requests = Vec::new();
    for (index, display) in displays.into_iter().enumerate() {
        let mut listen = address;
        let port = address
            .port()
            .checked_add(index as u16 + 1)
            .ok_or_else(|| controller_error("Not enough ports for all displays"))?;
        listen.set_port(port);
        sockets.push(std::net::UdpSocket::bind(listen).map_err(controller_error)?);
        requests.push(relay_agent::desktop::Request {
            host: true,
            keep_available: true,
            address: listen,
            peer: peer.clone(),
            display: display.id.0,
            control: true,
            gamepad: false,
            clipboard: true,
            files: true,
            clipboard_files: false,
            audio: false,
            microphone: false,
            audio_options: Default::default(),
            windowed: false,
            video_profile: Default::default(),
            keyboard_mapping: Default::default(),
            internet: None,
        });
    }
    drop(sockets);
    let started = sessions.start_host_screens(&requests)?;
    if let Err(failure) = connections.remember_host_screens(requests, address.to_string()) {
        sessions.stop_ids(&started)?;
        return Err(failure);
    }
    Ok(())
}

/// Revoke all saved screen access for this controller while keeping its pairing.
#[tauri::command]
pub fn unattended_disable(
    connections: tauri::State<'_, super::connections::Connections>,
    sessions: tauri::State<'_, super::session::Session>,
    peer: String,
) -> Result<()> {
    let stopped = sessions.stop_host_if_present(&peer, "");
    let revoked = connections.forget_host(Some(&peer), None);
    stopped.and(revoked)
}

/// Hosting is explicitly started by the local user and lasts until stopped.
#[tauri::command]
pub async fn host_start(
    state: tauri::State<'_, DevicesState>,
    background: tauri::State<'_, super::background::Background>,
    address: Option<String>,
    relay_url: Option<String>,
    relay_token: Option<String>,
) -> Result<()> {
    let mut host = state.host.lock().await;
    if host.runtime.as_ref().is_some_and(AgentRuntime::is_running) {
        return Err(controller_error("The host is already running"));
    }
    let config = host_config(address)?;
    host.stop().await;
    let (runtime, hosted) =
        start_runtime(config.clone(), relay_url.as_deref(), relay_token.as_deref()).await?;
    host.runtime = Some(runtime);
    host.desired = Some(config);
    host.hosted = hosted;
    host.relay_url = relay_url;
    host.relay_token = relay_token;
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
    allow_access: Option<bool>,
    connections: tauri::State<'_, super::connections::Connections>,
    sessions: tauri::State<'_, super::session::Session>,
) -> Result<()> {
    let host = state.host.lock().await;
    let runtime = host
        .runtime
        .as_ref()
        .ok_or_else(|| controller_error("Start the host first"))?;
    let mut completed = if approve && allow_access == Some(true) {
        if connections.has_any_host()? {
            return Err(controller_error(
                "Already sharing screens. Choose pair only instead.",
            ));
        }
        Some(runtime.subscribe_pairings())
    } else {
        None
    };
    let status = if approve {
        PairingStatus::Approved
    } else {
        PairingStatus::Denied
    };
    runtime
        .pairing_registry()
        .set_status(&request_id, status)
        .map_err(controller_error)?;
    drop(host);
    let Some(ref mut events) = completed else {
        return Ok(());
    };
    // Only the agent that completed this exact two-sided approval can trigger access.
    let peer = tokio::time::timeout(std::time::Duration::from_secs(120), async {
        loop {
            let (id, peer) = events.recv().await.map_err(controller_error)?;
            if id == request_id {
                return Result::Ok(peer);
            }
        }
    })
    .await
    .map_err(|_| controller_error("Confirmation timed out. No access granted."))??;
    unattended_enable(state, connections, sessions, peer).await
}

/// Revoke an inbound controller's trust. Active desktop sessions observe this change.
#[tauri::command]
pub async fn host_revoke(
    state: tauri::State<'_, DevicesState>,
    connections: tauri::State<'_, super::connections::Connections>,
    device_id: String,
) -> Result<()> {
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
    connections.forget_host(Some(&device_id), None)?;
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
            tunnels: Mutex::new(HashMap::new()),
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
            tunnels: Mutex::new(HashMap::new()),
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
