//! Locally approved, reusable connection settings.
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use relay_agent::desktop::Request;
use relay_identity::{DataRole, default_data_dir};
use relay_pairing::TrustStore;
use serde::{Deserialize, Serialize};
use tauri::State;

use super::session::Session;
use crate::{AppError, Result};

const MAX_FILE: u64 = 128 * 1024;
const MAX_CONNECTIONS: usize = 32;

fn error(message: impl ToString) -> AppError {
    AppError::Controller(message.to_string())
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    requests: Vec<Request>,
    #[serde(default)]
    quick_host_address: Option<String>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            version: 1,
            requests: Vec::new(),
            quick_host_address: None,
        }
    }
}

fn valid(request: &Request) -> bool {
    request.peer.len() == 64
        && request.peer.bytes().all(|c| c.is_ascii_hexdigit())
        && !request.display.is_empty()
        && request.display.len() <= 512
        && request.address.port() != 0
        && (!request.host || request.keep_available)
        && request
            .internet
            .as_ref()
            .is_none_or(|config| config.relay_token.is_none())
}

/// Saved keys identify a monitor or connector. Capture IDs are valid only for
/// the current OS session, so resolve them again before restoring access.
fn resolve_display(displays: &[relay_media::Display], key: &str) -> Result<String> {
    resolve_display_by(displays, key, |display| {
        relay_media::display_persistence_key(display).ok()
    })
}

fn resolve_display_by(
    displays: &[relay_media::Display],
    key: &str,
    identity: impl Fn(&relay_media::Display) -> Option<String>,
) -> Result<String> {
    let mut matches = displays.iter().filter(|display| {
        display.id.0 == key || identity(display).is_some_and(|saved| saved == key)
    });
    let display = matches
        .next()
        .ok_or_else(|| error("Saved display is unavailable. Reassign it in Displays."))?;
    if matches.next().is_some() {
        return Err(error(
            "Saved display identity is ambiguous. Reassign it in Displays.",
        ));
    }
    Ok(display.id.0.clone())
}

fn persistence_key(id: &str) -> Result<String> {
    let displays = relay_media::enumerate_displays().map_err(error)?;
    let display = displays
        .iter()
        .find(|display| display.id.0 == id)
        .ok_or_else(|| error("The selected display is no longer available"))?;
    relay_media::display_persistence_key(display).map_err(error)
}

fn resolve_request(mut request: Request) -> Result<Request> {
    if request.display.starts_with("dxgi:") || request.display.starts_with("x11:") {
        return Err(error(
            "This saved display used a temporary identity. Select and save the display again.",
        ));
    }
    let displays = relay_media::enumerate_displays().map_err(error)?;
    request.display = resolve_display(&displays, &request.display)?;
    Ok(request)
}

fn load(path: &Path) -> Result<Stored> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::default()),
        Err(e) => return Err(error(e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(error("Saved connections file is too large"));
    }
    let stored: Stored = serde_json::from_slice(&bytes).map_err(error)?;
    if stored.version != 1
        || stored.requests.len() > MAX_CONNECTIONS
        || !stored.requests.iter().all(valid)
    {
        return Err(error("Saved connections are invalid"));
    }
    Ok(stored)
}

fn save(path: &Path, stored: &Stored) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Invalid saved connections path"))?;
    fs::create_dir_all(parent).map_err(error)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    relay_identity::restrict_private_file(file.path()).map_err(error)?;
    serde_json::to_writer(&mut file, stored).map_err(error)?;
    file.flush().map_err(error)?;
    file.as_file().sync_all().map_err(error)?;
    file.persist(path).map_err(error)?;
    Ok(())
}

pub struct Connections {
    path: PathBuf,
    stored: Mutex<Stored>,
    load_error: Option<String>,
    restore_errors: Mutex<Vec<String>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    peer: String,
    name: Option<String>,
    display: String,
    display_label: Option<String>,
    host: bool,
    address: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionList {
    connections: Vec<View>,
    errors: Vec<String>,
}

impl Connections {
    pub fn new() -> Self {
        let path = default_data_dir(DataRole::Controller).join("connections.json");
        let (stored, load_error) = match load(&path) {
            Ok(stored) => (stored, None),
            Err(e) => (Stored::default(), Some(e.to_string())),
        };
        Self {
            path,
            stored: Mutex::new(stored),
            load_error,
            restore_errors: Mutex::new(Vec::new()),
        }
    }

    fn change(&self, edit: impl FnOnce(&mut Stored)) -> Result<()> {
        if let Some(e) = &self.load_error {
            return Err(error(format!("Saved connections could not be loaded: {e}")));
        }
        let mut current = self.stored.lock().map_err(error)?;
        let mut next = current.clone();
        edit(&mut next);
        if !next.requests.iter().any(|r| r.host) {
            next.quick_host_address = None;
        }
        if next.requests.len() > MAX_CONNECTIONS || !next.requests.iter().all(valid) {
            return Err(error("Saved connections exceed the allowed limits"));
        }
        save(&self.path, &next)?;
        *current = next;
        if let Ok(mut errors) = self.restore_errors.lock() {
            errors.clear();
        }
        Ok(())
    }

    pub(crate) fn remember(&self, mut request: Request) -> Result<()> {
        if request.host {
            request.keep_available = true;
        }
        if !valid(&request) {
            return Err(error(
                "This connection cannot be saved. Relay access tokens are never stored.",
            ));
        }
        let runtime_display = request.display.clone();
        request.display = persistence_key(&runtime_display)?;
        self.remember_resolved(request, Some(&runtime_display))
    }

    pub(crate) fn has_host(&self, peer: &str) -> Result<bool> {
        Ok(self
            .stored
            .lock()
            .map_err(error)?
            .requests
            .iter()
            .any(|r| r.host && r.peer == peer))
    }

    pub(crate) fn has_any_host(&self) -> Result<bool> {
        Ok(self
            .stored
            .lock()
            .map_err(error)?
            .requests
            .iter()
            .any(|r| r.host))
    }

    /// Persist the complete, locally approved screen set in one write.
    pub(crate) fn remember_host_screens(
        &self,
        requests: Vec<Request>,
        address: String,
    ) -> Result<()> {
        if self.has_any_host()?
            || requests.is_empty()
            || requests
                .iter()
                .any(|r| !r.host || !r.keep_available || !valid(r))
        {
            return Err(error(
                "Revoke existing shared access before enabling unattended access",
            ));
        }
        let mut saved = Vec::new();
        for mut request in requests {
            request.display = persistence_key(&request.display)?;
            saved.push(request);
        }
        self.change(|stored| {
            stored.requests.extend(saved);
            stored.quick_host_address = Some(address);
        })
    }

    fn quick_host_address(&self) -> Result<Option<String>> {
        Ok(self
            .stored
            .lock()
            .map_err(error)?
            .quick_host_address
            .clone())
    }

    fn remember_resolved(&self, request: Request, legacy_display: Option<&str>) -> Result<()> {
        let stored = self.stored.lock().map_err(error)?;
        let exists = stored.requests.iter().any(|r| {
            r.host == request.host && r.peer == request.peer && r.display == request.display
        });
        if !exists && stored.requests.len() >= MAX_CONNECTIONS {
            return Err(error("Remove a saved connection before adding another"));
        }
        drop(stored);
        self.change(|stored| {
            stored.requests.retain(|r| {
                !(r.host == request.host
                    && (r.display == request.display || legacy_display == Some(r.display.as_str()))
                    && (request.host || r.peer == request.peer))
            });
            stored.requests.push(request);
        })
    }

    pub(crate) fn forget_host(&self, peer: Option<&str>, display: Option<&str>) -> Result<()> {
        // A caller may use a current capture ID or the saved monitor key. An
        // unavailable legacy ID can still be removed directly from storage.
        let mut unresolved = None;
        let display = if let Some(id) = display {
            let stored = self.stored.lock().map_err(error)?;
            let is_saved = stored.requests.iter().any(|r| r.host && r.display == id);
            drop(stored);
            if is_saved || id.starts_with("win-monitor:") || id.starts_with("x11-output:") {
                Some(id.to_owned())
            } else {
                match persistence_key(id) {
                    Ok(key) => Some(key),
                    Err(error) if id.starts_with("dxgi:") || id.starts_with("x11:") => {
                        unresolved = Some(error.to_string());
                        None
                    }
                    Err(error) => return Err(error),
                }
            }
        } else {
            None
        };
        self.change(|stored| {
            stored.requests.retain(|r| {
                !(r.host
                    && peer.is_none_or(|p| p == r.peer)
                    && display.as_ref().is_none_or(|d| d == &r.display))
            })
        })?;
        if let Some(reason) = unresolved {
            return Err(error(format!(
                "The display was unavailable, so all matching saved sharing access was revoked. {reason}"
            )));
        }
        Ok(())
    }

    pub(crate) fn forget_controller(&self, peer: &str) -> Result<()> {
        self.change(|stored| {
            stored.requests.retain(|r| r.host || r.peer != peer);
        })
    }

    pub fn restore(&self, sessions: &Session) {
        let Ok(stored) = self.stored.lock() else {
            return;
        };
        for request in stored.requests.iter().filter(|r| r.host) {
            if let Err(e) = resolve_request(request.clone()).and_then(|r| sessions.start_request(r))
                && let Ok(mut errors) = self.restore_errors.lock()
            {
                errors.push(format!(
                    "Could not restore access to {}: {e}",
                    request.display
                ));
            }
        }
    }

    pub(crate) fn request(&self, peer: &str, display: &str, host: bool) -> Result<Request> {
        let request = self
            .stored
            .lock()
            .map_err(error)?
            .requests
            .iter()
            .find(|r| r.peer == peer && r.display == display && r.host == host)
            .cloned()
            .ok_or_else(|| error("Saved connection no longer exists"))?;
        resolve_request(request)
    }
}

fn endpoint(value: &str) -> Result<std::net::SocketAddr> {
    let address: std::net::SocketAddr = value.trim().parse().map_err(error)?;
    if address.port() == 0 || address.ip().is_unspecified() {
        return Err(error("Enter the host's reachable pairing address"));
    }
    Ok(address)
}

/// Discover only the screens this host has explicitly shared with this peer.
#[tauri::command]
pub async fn connection_screens(
    peer: String,
    address: String,
) -> Result<Vec<relay_protocol::message::DesktopScreen>> {
    let address = endpoint(&address)?;
    let directory = default_data_dir(DataRole::Controller);
    tokio::time::timeout(
        std::time::Duration::from_secs(12),
        relay_agent::desktop::catalog::fetch(&directory, &peer, address),
    )
    .await
    .map_err(error)?
    .map_err(error)
}

/// Connect to a shared screen. A switch stops the old viewer before assigning
/// the same physical display to the new authenticated session.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn connection_quick_connect(
    connections: State<'_, Connections>,
    sessions: State<'_, Session>,
    peer: String,
    address: String,
    port: Option<u16>,
    replace: Option<String>,
    windowed: Option<bool>,
    control: Option<bool>,
) -> Result<bool> {
    quick_connect(
        connections.inner(),
        sessions.inner(),
        peer,
        address,
        port,
        replace,
        (windowed, control),
    )
    .await
}

async fn quick_connect(
    connections: &Connections,
    sessions: &Session,
    peer: String,
    pairing_address: String,
    port: Option<u16>,
    replace: Option<String>,
    (windowed, control): (Option<bool>, Option<bool>),
) -> Result<bool> {
    let mut address = endpoint(&pairing_address)?;
    let screens = tokio::time::timeout(
        std::time::Duration::from_secs(12),
        relay_agent::desktop::catalog::fetch(
            &default_data_dir(DataRole::Controller),
            &peer,
            address,
        ),
    )
    .await
    .map_err(error)?
    .map_err(error)?;
    let screen = match port {
        Some(port) => screens.iter().find(|screen| screen.port == port),
        None => screens.first(),
    }.ok_or_else(|| error("This host has not shared any matching screens. Enable unattended access on the host first."))?;
    let screen_port = screen.port;
    address.set_port(screen_port);
    let (display, previous) = if let Some(id) = replace.as_deref() {
        let (display, key) = sessions.view_target(id, &peer)?;
        let previous = connections.request(&peer, &key, false)?;
        sessions.stop_view(id, &peer)?;
        let mut stopped = false;
        for _ in 0..100 {
            if !sessions.view_running(id)? {
                stopped = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        if !stopped {
            return Err(error("The previous viewer is still stopping. Try again."));
        }
        (display, Some(previous))
    } else {
        (sessions.free_display()?, None)
    };
    let control = previous
        .as_ref()
        .map_or(control.unwrap_or(true), |old| old.control)
        && relay_input::platform::capabilities()
            .iter()
            .any(|c| c.suppression);
    let request = Request {
        host: false,
        keep_available: false,
        address,
        peer: peer.clone(),
        display: display.clone(),
        control,
        gamepad: false,
        clipboard: previous.as_ref().is_none_or(|old| old.clipboard),
        files: previous.as_ref().is_none_or(|old| old.files),
        clipboard_files: false,
        audio: false,
        microphone: false,
        audio_options: Default::default(),
        windowed: previous
            .as_ref()
            .map_or(windowed.unwrap_or(false), |old| old.windowed),
        video_profile: Default::default(),
        keyboard_mapping: Default::default(),
        internet: None,
    };
    if let Err(failure) = sessions.start_request(request.clone()) {
        if let Some(previous) = previous
            && let Err(restore) = sessions.start_request(previous)
        {
            return Err(error(format!(
                "{failure}. Previous viewer could not be restored: {restore}"
            )));
        }
        return Err(failure);
    }
    if let Err(failure) = connections.remember(request) {
        sessions.stop_ids(&[format!("view:{display}")])?;
        return Err(failure);
    }
    if let Err(failure) =
        sessions.mark_quick_view(&display, peer, pairing_address, screens, screen_port)
    {
        sessions.stop_ids(&[format!("view:{display}")])?;
        return Err(failure);
    }
    Ok(control)
}

#[tauri::command]
pub fn connections_list(connections: State<'_, Connections>) -> Result<ConnectionList> {
    let stored = connections.stored.lock().map_err(error)?;
    let mut errors = connections.restore_errors.lock().map_err(error)?.clone();
    errors.extend(connections.load_error.iter().cloned());
    let displays = if stored.requests.is_empty() {
        Vec::new()
    } else {
        match relay_media::enumerate_displays() {
            Ok(displays) => displays,
            Err(error) => {
                errors.push(format!("Could not read local displays: {error}"));
                Vec::new()
            }
        }
    };
    let mut names = std::collections::BTreeMap::new();
    for role in [DataRole::Agent, DataRole::Controller] {
        if !stored
            .requests
            .iter()
            .any(|r| r.host == (role == DataRole::Agent))
        {
            continue;
        }
        match TrustStore::open(TrustStore::in_directory(&default_data_dir(role))) {
            Ok(store) => {
                for device in store.list() {
                    names.insert((role == DataRole::Agent, device.device_id), device.name);
                }
            }
            Err(e) => errors.push(format!("Could not read paired device names: {e}")),
        }
    }
    Ok(ConnectionList {
        connections: stored
            .requests
            .iter()
            .map(|r| View {
                peer: r.peer.clone(),
                name: names.get(&(r.host, r.peer.clone())).cloned(),
                display: r.display.clone(),
                display_label: resolve_display(&displays, &r.display)
                    .ok()
                    .and_then(|id| displays.iter().find(|display| display.id.0 == id))
                    .map(|display| display.name.clone()),
                host: r.host,
                address: r.address.to_string(),
            })
            .collect(),
        errors,
    })
}

#[tauri::command]
pub async fn connection_reconnect(
    connections: State<'_, Connections>,
    sessions: State<'_, Session>,
    devices: State<'_, super::devices::DevicesState>,
    peer: String,
    display: String,
) -> Result<()> {
    let mut request = connections.request(&peer, &display, false)?;
    let mut pairing_address = None;
    if request.internet.is_none()
        && let Some(address) = devices.current_lan_address(&peer)
        && !address.ip().is_unspecified()
    {
        // Discovery supplies the current IP. Preserve the explicitly chosen
        // desktop port and authenticate the peer using its saved certificate.
        request.address.set_ip(address.ip());
        pairing_address = Some(address);
    }
    let catalog = if let Some(address) = pairing_address {
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            relay_agent::desktop::catalog::fetch(
                &default_data_dir(DataRole::Controller),
                &peer,
                address,
            ),
        )
        .await
        .ok()
        .and_then(|result| result.ok())
        .filter(|screens| {
            screens
                .iter()
                .any(|screen| screen.port == request.address.port())
        })
        .zip(pairing_address)
    } else {
        None
    };
    let runtime_display = request.display.clone();
    let port = request.address.port();
    sessions.start_request(request)?;
    if let Some((screens, address)) = catalog
        && let Err(failure) =
            sessions.mark_quick_view(&runtime_display, peer, address.to_string(), screens, port)
    {
        sessions.stop_ids(&[format!("view:{runtime_display}")])?;
        return Err(failure);
    }
    Ok(())
}

#[tauri::command]
pub fn connection_forget(
    connections: State<'_, Connections>,
    sessions: State<'_, Session>,
    peer: String,
    display: String,
    host: bool,
) -> Result<()> {
    if host {
        // Keep the saved identity through revocation. A runtime display ID
        // can change or be reused while a host session is still active.
        let stopped = sessions.stop_host_if_present(&peer, &display);
        let revoked = connections.forget_host(Some(&peer), Some(&display));
        return stopped.and(revoked);
    }
    connections.change(|stored| {
        stored
            .requests
            .retain(|r| r.host || r.peer != peer || r.display != display)
    })
}

pub fn setup(app: &mut tauri::App) {
    use tauri::{Emitter, Manager};
    let connections = app.state::<Connections>();
    connections.restore(app.state::<Session>().inner());
    if let Ok(Some(address)) = connections.quick_host_address() {
        let devices = app.state::<super::devices::DevicesState>();
        tauri::async_runtime::block_on(async {
            if let Err(error) = devices.host.lock().await.restore(&address) {
                tracing::error!(%error, "could not restore the unattended connection service");
            }
        });
    }
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(150));
        loop {
            tick.tick().await;
            let sessions = handle.state::<Session>();
            let next = match sessions.take_screen_switch() {
                Ok(next) => next,
                Err(error) => {
                    tracing::warn!(%error, "Could not read the screen switch shortcut");
                    None
                }
            };
            if let Some((peer, address, port, id)) = next {
                let connections = handle.state::<Connections>();
                if let Err(error) = quick_connect(
                    connections.inner(),
                    sessions.inner(),
                    peer,
                    address,
                    Some(port),
                    Some(id),
                    (None, None),
                )
                .await
                {
                    tracing::warn!(%error, "Could not switch remote screens");
                    if let Err(emit_error) = handle.emit("screen-switch-error", error.to_string()) {
                        tracing::warn!(%emit_error, "Could not notify the interface of the screen switch failure");
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(host: bool) -> Request {
        serde_json::from_value(serde_json::json!({
            "host": host,
            "keepAvailable": false,
            "address": "127.0.0.1:51821",
            "peer": "b".repeat(64),
            "display": "display-1",
            "control": true,
            "clipboard": false,
            "files": false
        }))
        .unwrap()
    }

    #[test]
    fn saved_access_is_explicit_and_can_be_revoked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let connections = Connections {
            path: path.clone(),
            stored: Mutex::new(Stored::default()),
            load_error: None,
            restore_errors: Mutex::new(Vec::new()),
        };
        let mut saved_request = request(true);
        saved_request.keep_available = true;
        saved_request.display = "x11-output:HDMI-1".into();
        connections.remember_resolved(saved_request, None).unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(saved.requests.len(), 1);
        assert!(saved.requests[0].keep_available);
        connections
            .forget_host(Some(&"b".repeat(64)), Some("x11-output:HDMI-1"))
            .unwrap();
        assert!(load(&path).unwrap().requests.is_empty());
        let mut token_request = request(false);
        token_request.internet = Some(relay_connectivity::InternetConfig {
            relay_url: "https://example.com".into(),
            ticket: "relay1.test".into(),
            relay_token: Some("secret".into()),
        });
        assert!(connections.remember(token_request).is_err());
    }

    #[test]
    fn saved_display_resolves_new_runtime_ids_and_rejects_ambiguity() {
        let display = |id: &str| relay_media::Display {
            id: relay_media::DisplayId(id.into()),
            name: "HDMI-1".into(),
            size: relay_media::Size {
                width: 1920,
                height: 1080,
            },
            bounds: relay_media::Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            refresh_hz: None,
            adapter: "test".into(),
        };
        let identity = |_: &relay_media::Display| Some("x11-output:HDMI-1".into());
        let displays = [display("x11:42")];
        assert_eq!(
            resolve_display_by(&displays, "x11-output:HDMI-1", identity).unwrap(),
            "x11:42"
        );
        assert_eq!(
            resolve_display_by(&displays, "x11:42", identity).unwrap(),
            "x11:42"
        );
        assert!(resolve_display_by(&displays, "missing", identity).is_err());
        assert!(
            resolve_display_by(
                &[display("x11:42"), display("x11:43")],
                "x11-output:HDMI-1",
                identity
            )
            .is_err()
        );
    }

    #[test]
    fn legacy_runtime_ids_require_a_new_display_selection() {
        let mut old = request(false);
        old.display = "x11:42".into();
        assert!(resolve_request(old).is_err());
    }

    #[test]
    fn corrupt_or_oversized_storage_is_never_restored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        assert!(load(&path).unwrap().requests.is_empty());
        fs::write(&path, b"{\"version\":2,\"requests\":[]}").unwrap();
        assert!(load(&path).is_err());
        fs::write(&path, vec![b'x'; MAX_FILE as usize + 1]).unwrap();
        assert!(load(&path).is_err());
    }
}
