//! Foreground sessions. Commands are local to the main webview.
use crate::{AppError, Result};
use relay_agent::desktop::{BandwidthBudget, Desktop, Flow, Request, Status, libraries};
use relay_files::libraries::{Library, LibraryStore};
use relay_identity::{DataRole, default_data_dir};
use relay_input::SwitchShortcut;
use relay_protocol::message::DesktopScreen;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::State;

#[derive(Default)]
pub struct Session(Mutex<Pool>);

#[derive(Default)]
struct Pool {
    desktops: BTreeMap<String, Desktop>,
    host_bindings: BTreeMap<String, HostBinding>,
    view_ports: BTreeMap<String, u16>,
    quick_views: BTreeMap<String, QuickView>,
    gamepad_sessions: BTreeSet<String>,
    downloads: BTreeSet<PathBuf>,
    flow: Option<Flow>,
    shortcuts: Option<(SwitchShortcut, SwitchShortcut)>,
    bandwidth: BandwidthBudget,
}

struct QuickView {
    peer: String,
    address: String,
    screens: Vec<DesktopScreen>,
    port: u16,
}

#[derive(Clone, Copy)]
struct HostBinding {
    port: u16,
    audio: bool,
    microphone: bool,
}

impl Session {
    pub(crate) fn mark_quick_view(
        &self,
        display: &str,
        peer: String,
        address: String,
        screens: Vec<DesktopScreen>,
        port: u16,
    ) -> Result<()> {
        let mut pool = self.0.lock().map_err(error)?;
        if let Some(flow) = &pool.flow {
            flow.set_screen_switching(display, screens.len() > 1)
                .map_err(error)?;
        }
        pool.quick_views.insert(
            format!("view:{display}"),
            QuickView {
                peer,
                address,
                screens,
                port,
            },
        );
        Ok(())
    }

    /// Resolve a native shortcut against the current authenticated screen list.
    pub(crate) fn take_screen_switch(&self) -> Result<Option<(String, String, u16, String)>> {
        let pool = self.0.lock().map_err(error)?;
        let Some(flow) = &pool.flow else {
            return Ok(None);
        };
        let Some((display, forward)) = flow.take_screen_request().map_err(error)? else {
            return Ok(None);
        };
        let id = format!("view:{display}");
        let Some(view) = pool.quick_views.get(&id) else {
            return Ok(None);
        };
        let Some(index) = view
            .screens
            .iter()
            .position(|screen| screen.port == view.port)
        else {
            return Ok(None);
        };
        let count = view.screens.len();
        if count < 2 {
            return Ok(None);
        }
        let next = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        Ok(Some((
            view.peer.clone(),
            view.address.clone(),
            view.screens[next].port,
            id,
        )))
    }

    pub(crate) fn start_request(&self, request: Request) -> Result<()> {
        self.0.lock().map_err(error)?.start(request)
    }

    /// Start a locally approved set of host screens, stopping only newly started
    /// sessions if any synchronous preflight fails.
    pub(crate) fn start_host_screens(&self, requests: &[Request]) -> Result<Vec<String>> {
        let mut pool = self.0.lock().map_err(error)?;
        let mut started: Vec<String> = Vec::new();
        for request in requests {
            if !request.host {
                return Err(error("Expected a host screen"));
            }
            if let Err(failure) = pool.start(request.clone()) {
                for id in &started {
                    pool.stop(Some(id))?;
                }
                return Err(failure);
            }
            started.push(format!("host:{}", request.display));
        }
        Ok(started)
    }

    pub(crate) fn stop_ids(&self, ids: &[String]) -> Result<()> {
        let mut pool = self.0.lock().map_err(error)?;
        for id in ids {
            pool.stop(Some(id))?;
        }
        Ok(())
    }

    pub(crate) fn free_display(&self) -> Result<String> {
        let mut pool = self.0.lock().map_err(error)?;
        let sessions = pool.list()?;
        let mut displays = relay_media::enumerate_displays().map_err(error)?;
        displays.sort_by_key(|d| {
            (
                d.bounds.x != 0 || d.bounds.y != 0,
                d.bounds.x,
                d.bounds.y,
                d.id.0.clone(),
            )
        });
        displays
            .into_iter()
            .find(|display| {
                let key = relay_media::display_persistence_key(display).ok();
                !sessions.iter().any(|s| {
                    running(&s.status)
                        && display_conflicts(&s.status, &display.id.0, key.as_deref())
                })
            })
            .map(|d| d.id.0)
            .ok_or_else(|| error("All local displays are already assigned"))
    }

    pub(crate) fn view_target(&self, id: &str, peer: &str) -> Result<(String, String)> {
        let mut pool = self.0.lock().map_err(error)?;
        let session = pool
            .list()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| error("The selected session has ended"))?;
        if session.status.host || session.status.peer != peer || !running(&session.status) {
            return Err(error(
                "The selected session no longer belongs to this computer",
            ));
        }
        let key = session
            .status
            .display_key
            .ok_or_else(|| error("This display cannot be saved"))?;
        Ok((session.status.display_id, key))
    }

    pub(crate) fn stop_view(&self, id: &str, peer: &str) -> Result<()> {
        self.view_target(id, peer)?;
        self.0.lock().map_err(error)?.stop(Some(id))
    }

    pub(crate) fn view_running(&self, id: &str) -> Result<bool> {
        Ok(self
            .0
            .lock()
            .map_err(error)?
            .list()?
            .iter()
            .any(|s| s.id == id && running(&s.status)))
    }

    pub(crate) fn stop_host_if_present(&self, peer: &str, saved_display: &str) -> Result<()> {
        let mut pool = self.0.lock().map_err(error)?;
        let sessions: Vec<_> = pool
            .list()?
            .into_iter()
            .filter(|session| revoke_host_matches(&session.status, peer, saved_display))
            .map(|session| session.id)
            .collect();
        for session in sessions {
            pool.stop(Some(&session))?;
        }
        Ok(())
    }

    /// Updates must not interrupt a connecting or connected desktop.
    pub(crate) fn has_active(&self) -> Result<bool> {
        Ok(self
            .0
            .lock()
            .map_err(error)?
            .list()?
            .iter()
            .any(|session| running(&session.status)))
    }

    /// Identify active incoming desktop sessions for local notifications.
    pub(crate) fn connected_hosts(&self) -> Result<Vec<String>> {
        Ok(self
            .0
            .lock()
            .map_err(error)?
            .list()?
            .into_iter()
            .filter(|session| session.status.host && session.status.phase == "connected")
            .map(|session| session.id)
            .collect())
    }

    /// Apply registered shortcuts to the shared input hook.
    pub fn set_shortcuts(&self, shortcuts: Option<(SwitchShortcut, SwitchShortcut)>) -> Result<()> {
        let mut pool = self.0.lock().map_err(error)?;
        if let Some(flow) = &pool.flow {
            flow.set_switch_shortcuts(shortcuts).map_err(error)?;
        }
        pool.shortcuts = shortcuts;
        Ok(())
    }

    fn remember_download(&self, path: &str) -> Result<()> {
        let root = dirs::home_dir()
            .ok_or_else(|| error("Home directory unavailable"))?
            .join("Relay Inbox");
        let path = checked_download(Path::new(path), &root)?;
        let mut pool = self.0.lock().map_err(error)?;
        if pool.downloads.len() >= 256 {
            pool.downloads.pop_first();
        }
        pool.downloads.insert(path);
        Ok(())
    }

    fn drag_path(&self, path: &Path) -> Result<PathBuf> {
        let root = dirs::home_dir()
            .ok_or_else(|| error("Home directory unavailable"))?
            .join("Relay Inbox");
        let path = checked_download(path, &root)?;
        if !self.0.lock().map_err(error)?.downloads.contains(&path) {
            return Err(error(
                "Only files downloaded by this Relay session can be dragged",
            ));
        }
        Ok(path)
    }
}

fn checked_download(path: &Path, root: &Path) -> Result<PathBuf> {
    if !root.symlink_metadata().map_err(error)?.file_type().is_dir() {
        return Err(error("Relay Inbox is not a regular directory"));
    }
    if !path
        .symlink_metadata()
        .map_err(error)?
        .file_type()
        .is_file()
    {
        return Err(error("Downloaded item is not a regular file"));
    }
    let path = path.canonicalize().map_err(error)?;
    let root = root.canonicalize().map_err(error)?;
    if !path.starts_with(root) {
        return Err(error("Downloaded file is outside Relay Inbox"));
    }
    Ok(path)
}

fn error(e: impl ToString) -> AppError {
    AppError::Controller(e.to_string())
}

fn running(status: &Status) -> bool {
    matches!(status.phase.as_str(), "connecting" | "connected")
}

/// Capture the authorized peer and monitor before stopping a host session.
/// The UI session ID may still contain an obsolete runtime display ID.
fn host_revocation(status: &Status) -> Option<(String, Option<String>)> {
    (status.host && !status.peer.is_empty())
        .then(|| (status.peer.clone(), status.display_key.clone()))
}

/// Revoke by the saved monitor identity, even after its runtime ID changes.
/// If a legacy key or an unidentified monitor cannot be matched safely, stop
/// the affected peer's sessions conservatively.
fn revoke_host_matches(status: &Status, peer: &str, saved_display: &str) -> bool {
    if !status.host || status.peer != peer {
        return false;
    }
    let stable =
        saved_display.starts_with("win-monitor:") || saved_display.starts_with("x11-output:");
    !stable
        || status
            .display_key
            .as_deref()
            .is_none_or(|key| key == saved_display)
}

/// A session may retain its original UI ID after its monitor gets a new
/// runtime capture ID. Compare stable identities as well as current IDs.
fn display_conflicts(status: &Status, display_id: &str, display_key: Option<&str>) -> bool {
    status.display_id == display_id
        || display_key.is_some_and(|key| status.display_key.as_deref() == Some(key))
}

/// Bind a file send to the peer the user selected, even if a session ID was reused.
fn check_file_target(status: &Status, expected_peer: &str) -> Result<()> {
    if expected_peer.is_empty() || status.peer != expected_peer {
        return Err(error(
            "File destination changed. Select the destination again.",
        ));
    }
    if status.host || status.phase != "connected" || !status.files {
        return Err(error(
            "The selected session no longer allows file transfers",
        ));
    }
    Ok(())
}

#[derive(Serialize)]
pub struct SessionInfo {
    id: String,
    #[serde(rename = "listenPort")]
    listen_port: Option<u16>,
    #[serde(rename = "remotePort")]
    remote_port: Option<u16>,
    #[serde(flatten)]
    status: Status,
}

impl Pool {
    fn validate_gamepad(&self, active: &[&SessionInfo], requested: bool) -> Result<()> {
        if requested
            && active
                .iter()
                .any(|session| self.gamepad_sessions.contains(&session.id))
        {
            return Err(error(
                "Gamepad forwarding can be enabled on only one session at a time",
            ));
        }
        Ok(())
    }

    fn validate_host_shares(&self, active: &[&SessionInfo], request: &Request) -> Result<()> {
        for session in active {
            let binding = self
                .host_bindings
                .get(&session.id)
                .ok_or_else(|| error("Host session binding unavailable"))?;
            if session.status.peer != request.peer {
                return Err(error(
                    "All shared displays must use the same paired controller",
                ));
            }
            if binding.port == request.address.port() {
                return Err(error(
                    "Choose a different listen port for each shared display",
                ));
            }
            if (binding.audio || binding.microphone) && (request.audio || request.microphone) {
                return Err(error("Audio can be enabled on one shared display"));
            }
        }
        Ok(())
    }

    fn list(&mut self) -> Result<Vec<SessionInfo>> {
        let mut result = Vec::new();
        let mut idle = Vec::new();
        for (id, desktop) in &mut self.desktops {
            let status = desktop.status().map_err(error)?;
            if status.phase == "idle" {
                idle.push(id.clone());
            } else {
                result.push(SessionInfo {
                    id: id.clone(),
                    listen_port: self.host_bindings.get(id).map(|binding| binding.port),
                    remote_port: self.view_ports.get(id).copied(),
                    status,
                });
            }
        }
        for id in idle {
            self.desktops.remove(&id);
            self.host_bindings.remove(&id);
            self.view_ports.remove(&id);
            if self.quick_views.remove(&id).is_some()
                && let Some(display) = id.strip_prefix("view:")
                && let Some(flow) = &self.flow
            {
                flow.set_screen_switching(display, false).map_err(error)?;
            }
        }
        if !result
            .iter()
            .any(|session| !session.status.host && running(&session.status))
        {
            self.flow.take();
        }
        Ok(result)
    }

    fn start(&mut self, request: Request) -> Result<()> {
        let statuses = self.list()?;
        let active: Vec<_> = statuses.iter().filter(|s| running(&s.status)).collect();
        if active.len() >= 16 || active.iter().any(|s| s.status.host != request.host) {
            return Err(error(
                "Sharing and viewing cannot run together, and at most 16 sessions can be open",
            ));
        }
        self.validate_gamepad(&active, request.gamepad)?;
        if request.host {
            self.validate_host_shares(&active, &request)?;
        }
        let id = if request.host {
            format!("host:{}", request.display)
        } else {
            format!("view:{}", request.display)
        };
        if active.iter().any(|s| s.id == id) {
            return Err(error("This display already has a session"));
        }
        let displays = relay_media::enumerate_displays().map_err(error)?;
        let selected = displays
            .iter()
            .find(|display| display.id.0 == request.display)
            .ok_or_else(|| error("Display disconnected"))?;
        let key = relay_media::display_persistence_key(selected).ok();
        if active
            .iter()
            .any(|session| display_conflicts(&session.status, &request.display, key.as_deref()))
        {
            return Err(error("This display already has a session"));
        }
        self.desktops
            .retain(|id, _| active.iter().any(|session| &session.id == id));
        self.host_bindings
            .retain(|id, _| active.iter().any(|session| &session.id == id));
        let role = if request.host {
            DataRole::Agent
        } else {
            DataRole::Controller
        };
        let mut desktop = Desktop::for_role(role).map_err(error)?;
        desktop.set_bandwidth_budget(self.bandwidth.clone());
        let gamepad = request.gamepad;
        let remote_port = request.address.port();
        let binding = request.host.then_some(HostBinding {
            port: request.address.port(),
            audio: request.audio,
            microphone: request.microphone,
        });
        if !request.host && request.control && !request.windowed {
            if self.flow.as_ref().is_none_or(Flow::is_stopped) {
                let flow = Flow::new().map_err(error)?;
                flow.set_switch_shortcuts(self.shortcuts).map_err(error)?;
                self.flow = Some(flow);
            }
            let flow = self
                .flow
                .as_ref()
                .ok_or_else(|| error("Input flow unavailable"))?
                .handle();
            desktop.start_with_flow(request, flow).map_err(error)?;
        } else {
            desktop.start(request).map_err(error)?;
        }
        if let Some(binding) = binding {
            self.host_bindings.insert(id.clone(), binding);
        } else {
            self.view_ports.insert(id.clone(), remote_port);
        }
        self.gamepad_sessions
            .retain(|id| active.iter().any(|session| &session.id == id));
        if gamepad {
            self.gamepad_sessions.insert(id.clone());
        }
        self.desktops.insert(id, desktop);
        Ok(())
    }

    fn stop(&mut self, id: Option<&str>) -> Result<()> {
        if let Some(id) = id {
            self.desktops
                .get_mut(id)
                .ok_or_else(|| error("Session no longer exists"))?
                .stop()
                .map_err(error)?;
        } else {
            for desktop in self.desktops.values_mut() {
                desktop.stop().map_err(error)?;
            }
            self.flow.take();
        }
        Ok(())
    }

    fn send_file(&mut self, id: Option<&str>, expected_peer: &str, path: PathBuf) -> Result<()> {
        self.send_files(id, expected_peer, vec![path])
    }

    fn send_files(
        &mut self,
        id: Option<&str>,
        expected_peer: &str,
        paths: Vec<PathBuf>,
    ) -> Result<()> {
        let id = match id {
            Some(id) => id.to_owned(),
            None => {
                let eligible: Vec<_> = self
                    .list()?
                    .into_iter()
                    .filter(|s| !s.status.host && s.status.phase == "connected" && s.status.files)
                    .map(|s| s.id)
                    .collect();
                if eligible.len() != 1 {
                    return Err(error("Select one session with file access"));
                }
                eligible[0].clone()
            }
        };
        let desktop = self
            .desktops
            .get_mut(&id)
            .ok_or_else(|| error("Session no longer exists"))?;
        let status = desktop.status().map_err(error)?;
        check_file_target(&status, expected_peer)?;
        desktop.send_files(paths).map_err(error)
    }
    fn library_request(
        &mut self,
        id: &str,
        request: libraries::Request,
    ) -> Result<tokio::sync::oneshot::Receiver<std::result::Result<libraries::Response, String>>>
    {
        self.desktops
            .get_mut(id)
            .ok_or_else(|| error("Session no longer exists"))?
            .library_request(request)
            .map_err(error)
    }
}

/// Enumerate local session workers and their current status.
#[tauri::command]
pub fn sessions_list(state: State<'_, Session>) -> Result<Vec<SessionInfo>> {
    state.0.lock().map_err(error)?.list()
}

/// The local user authorizes a specific key, display and capabilities.
#[tauri::command]
pub fn session_start(
    state: State<'_, Session>,
    connections: State<'_, super::connections::Connections>,
    mut request: Request,
    remember_access: Option<bool>,
) -> Result<()> {
    let remember = remember_access.unwrap_or(false);
    if remember && request.host {
        request.keep_available = true;
    }
    state.start_request(request.clone())?;
    if remember && let Err(e) = connections.remember(request.clone()) {
        let id = format!(
            "{}:{}",
            if request.host { "host" } else { "view" },
            request.display
        );
        state.0.lock().map_err(error)?.stop(Some(&id))?;
        return Err(e);
    }
    Ok(())
}

/// Stop one session or, when no ID is supplied, all sessions.
#[tauri::command]
pub fn session_stop(
    state: State<'_, Session>,
    connections: State<'_, super::connections::Connections>,
    id: Option<String>,
    forget_access: Option<bool>,
) -> Result<()> {
    let forget = forget_access.unwrap_or(true);
    let (stopped, target) = {
        let mut pool = state.0.lock().map_err(error)?;
        let target = if forget {
            id.as_deref()
                .filter(|id| id.starts_with("host:"))
                .and_then(|id| pool.desktops.get_mut(id))
                .and_then(|desktop| match desktop.status() {
                    Ok(status) => host_revocation(&status),
                    Err(error) => {
                        tracing::warn!(%error, "Could not identify stopped host session");
                        None
                    }
                })
        } else {
            None
        };
        (pool.stop(id.as_deref()), target)
    };
    if !forget {
        return stopped;
    }
    let revoked = match (id.as_deref(), target) {
        (Some(id), Some((peer, display))) if id.starts_with("host:") => {
            connections.forget_host(Some(&peer), display.as_deref())
        }
        // If a running host could not be identified, revoke all saved host
        // access rather than resolve an obsolete or reused runtime ID.
        (Some(id), None) if id.starts_with("host:") && stopped.is_ok() => {
            connections.forget_host(None, None)
        }
        (None, _) => connections.forget_host(None, None),
        _ => Ok(()),
    };
    stopped.and(revoked)
}

/// Accept only a local path for an explicitly authorized file session.
#[tauri::command]
pub fn session_send_file(
    state: State<'_, Session>,
    path: PathBuf,
    id: Option<String>,
    expected_peer: String,
) -> Result<()> {
    state
        .0
        .lock()
        .map_err(error)?
        .send_file(id.as_deref(), &expected_peer, path)
}

/// Queue one native file-drop selection for an authorized desktop session.
#[tauri::command]
pub fn session_send_files(
    state: State<'_, Session>,
    paths: Vec<PathBuf>,
    id: Option<String>,
    expected_peer: String,
) -> Result<()> {
    state
        .0
        .lock()
        .map_err(error)?
        .send_files(id.as_deref(), &expected_peer, paths)
}

/// Browse or download from a host's explicitly shared read-only libraries.
#[tauri::command]
pub async fn library_request(
    state: State<'_, Session>,
    id: String,
    request: libraries::Request,
) -> Result<libraries::Response> {
    let reply = state
        .0
        .lock()
        .map_err(error)?
        .library_request(&id, request)?;
    let response = reply.await.map_err(error)?.map_err(error)?;
    if let libraries::Response::Downloaded { path } = &response {
        state.remember_download(path)?;
    }
    Ok(response)
}

/// Start a native file drag for a previously downloaded library file.
#[tauri::command]
pub fn drag_downloaded(
    window: tauri::Window,
    state: State<'_, Session>,
    path: PathBuf,
) -> Result<()> {
    let path = state.drag_path(&path)?;
    let item = drag::DragItem::Files(vec![path]);
    let image = drag::Image::Raw(include_bytes!("../../icons/32x32.png").to_vec());
    drag::start_drag(
        #[cfg(target_os = "linux")]
        &window.gtk_window().map_err(error)?,
        #[cfg(windows)]
        &window,
        item,
        image,
        |result, _| tracing::debug!(?result, "Native file drag ended"),
        Default::default(),
    )
    .map_err(error)
}
fn library_store() -> LibraryStore {
    LibraryStore::new(default_data_dir(DataRole::Agent))
}

/// Local host configuration. These paths are never sent to a peer.
#[tauri::command]
pub fn libraries_list() -> Result<Vec<Library>> {
    library_store().list().map_err(error)
}

/// The local user explicitly grants read-only access to this folder.
#[tauri::command]
pub fn libraries_add(name: String, path: PathBuf) -> Result<Library> {
    library_store().add(name, &path).map_err(error)
}

/// Revoke a locally shared folder.
#[tauri::command]
pub fn libraries_remove(id: String) -> Result<()> {
    library_store()
        .remove(id.parse().map_err(error)?)
        .map_err(error)
}

#[derive(Serialize)]
pub struct Monitor {
    id: String,
    label: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// Local monitor metadata only. Never opens a capture session.
#[tauri::command]
pub fn session_displays() -> Result<Vec<Monitor>> {
    Ok(relay_media::enumerate_displays()
        .map_err(error)?
        .into_iter()
        .map(|d| Monitor {
            id: d.id.0,
            label: d.name,
            x: d.bounds.x,
            y: d.bounds.y,
            width: d.bounds.width,
            height: d.bounds.height,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_pool_rejects_file_sends_and_can_stop() {
        let mut pool = Pool::default();
        assert!(pool.list().unwrap().is_empty());
        assert!(pool.send_file(None, "peer", "test".into()).is_err());
        assert!(
            pool.send_file(Some("missing"), "peer", "test".into())
                .is_err()
        );
        pool.stop(None).unwrap();
    }

    #[test]
    fn file_target_requires_the_selected_peer_and_current_grant() {
        let mut status = Status {
            phase: "connected".into(),
            peer: "selected-peer".into(),
            files: true,
            ..Default::default()
        };
        assert!(check_file_target(&status, "selected-peer").is_ok());
        assert!(check_file_target(&status, "").is_err());
        assert!(check_file_target(&status, "different-peer").is_err());
        status.files = false;
        assert!(check_file_target(&status, "selected-peer").is_err());
        status.files = true;
        status.host = true;
        assert!(check_file_target(&status, "selected-peer").is_err());
        status.host = false;
        status.phase = "connecting".into();
        assert!(check_file_target(&status, "selected-peer").is_err());
    }

    #[test]
    fn shared_displays_require_one_controller_and_distinct_ports() {
        let mut pool = Pool::default();
        pool.host_bindings.insert(
            "host:left".into(),
            HostBinding {
                port: 51821,
                audio: false,
                microphone: false,
            },
        );
        let existing = SessionInfo {
            id: "host:left".into(),
            listen_port: Some(51821),
            remote_port: None,
            status: Status {
                host: true,
                peer: "controller".into(),
                phase: "connected".into(),
                ..Default::default()
            },
        };
        let mut request = Request {
            keep_available: false,
            host: true,
            address: "127.0.0.1:51822".parse().unwrap(),
            peer: "controller".into(),
            display: "right".into(),
            control: true,
            clipboard: false,
            files: false,
            clipboard_files: false,
            audio: true,
            microphone: false,
            audio_options: Default::default(),
            gamepad: false,
            windowed: false,
            video_profile: Default::default(),
            keyboard_mapping: Default::default(),
            internet: None,
        };
        assert!(pool.validate_host_shares(&[&existing], &request).is_ok());
        request.address.set_port(51821);
        assert!(pool.validate_host_shares(&[&existing], &request).is_err());
        request.address.set_port(51822);
        request.peer = "other".into();
        assert!(pool.validate_host_shares(&[&existing], &request).is_err());
        request.peer = "controller".into();
        request.clipboard = true;
        assert!(pool.validate_host_shares(&[&existing], &request).is_ok());
    }

    #[test]
    fn stopping_sharing_revokes_the_original_monitor_not_a_reused_runtime_id() {
        let mut status = Status {
            host: true,
            peer: "controller".into(),
            display_id: "old-runtime-id".into(),
            display_key: Some("x11-output:HDMI-1".into()),
            ..Default::default()
        };
        let before = host_revocation(&status);
        status.display_id = "new-runtime-id".into();
        assert_eq!(host_revocation(&status), before);
        assert_eq!(
            before,
            Some(("controller".into(), Some("x11-output:HDMI-1".into())))
        );
        status.display_key = None;
        assert_eq!(host_revocation(&status), Some(("controller".into(), None)));
        status.peer.clear();
        assert_eq!(host_revocation(&status), None);
        status.host = false;
        assert_eq!(host_revocation(&status), None);
    }

    #[test]
    fn revocation_uses_saved_identity_after_a_display_id_change() {
        let mut status = Status {
            host: true,
            peer: "controller".into(),
            display_id: "new-runtime-id".into(),
            display_key: Some("win-monitor:original".into()),
            ..Default::default()
        };
        assert!(revoke_host_matches(
            &status,
            "controller",
            "win-monitor:original"
        ));
        assert!(!revoke_host_matches(
            &status,
            "controller",
            "win-monitor:other"
        ));
        assert!(!revoke_host_matches(
            &status,
            "another-peer",
            "win-monitor:original"
        ));
        // A legacy runtime ID cannot safely identify a monitor after a change.
        assert!(revoke_host_matches(&status, "controller", "dxgi:old-id"));
        status.display_key = None;
        assert!(revoke_host_matches(
            &status,
            "controller",
            "win-monitor:original"
        ));
        status.host = false;
        assert!(!revoke_host_matches(
            &status,
            "controller",
            "win-monitor:original"
        ));
    }

    #[test]
    fn display_assignments_remain_exclusive_after_runtime_id_changes() {
        let status = Status {
            display_id: "new-runtime-id".into(),
            display_key: Some("monitor-key".into()),
            ..Default::default()
        };
        assert!(display_conflicts(&status, "new-runtime-id", None));
        assert!(display_conflicts(
            &status,
            "another-runtime-id",
            Some("monitor-key")
        ));
        assert!(!display_conflicts(
            &status,
            "another-runtime-id",
            Some("other-monitor")
        ));
        assert!(!display_conflicts(&status, "another-runtime-id", None));
    }

    #[test]
    fn gamepad_is_exclusive_only_for_active_sessions() {
        let mut pool = Pool::default();
        pool.gamepad_sessions.insert("host:left".into());
        let existing = SessionInfo {
            id: "host:left".into(),
            listen_port: Some(51821),
            remote_port: None,
            status: Status::default(),
        };
        let other = SessionInfo {
            id: "host:right".into(),
            listen_port: Some(51822),
            remote_port: None,
            status: Status::default(),
        };
        assert!(pool.validate_gamepad(&[&existing], true).is_err());
        assert!(pool.validate_gamepad(&[&existing], false).is_ok());
        assert!(pool.validate_gamepad(&[&other], true).is_ok());
        assert!(pool.validate_gamepad(&[], true).is_ok());
    }

    #[test]
    fn drag_paths_must_be_regular_files_inside_the_inbox() {
        let directory = tempfile::tempdir().unwrap();
        let inbox = directory.path().join("inbox");
        std::fs::create_dir(&inbox).unwrap();
        let file = inbox.join("file.txt");
        let outside = directory.path().join("outside.txt");
        std::fs::write(&file, b"file").unwrap();
        std::fs::write(&outside, b"outside").unwrap();
        assert!(checked_download(&file, &inbox).is_ok());
        assert!(checked_download(&outside, &inbox).is_err());
        assert!(checked_download(&inbox, &inbox).is_err());
    }
}
