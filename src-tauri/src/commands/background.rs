//! Opt-in desktop startup, tray operation and host recovery.
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use relay_identity::{DataRole, default_data_dir};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Manager, WindowEvent,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_autostart::ManagerExt;
#[cfg(windows)]
use tauri_plugin_notification::NotificationExt;

use super::{devices::DevicesState, session::Session};
use crate::{AppError, Result};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    keep_running: bool,
    start_in_tray: bool,
    restore_address: Option<String>,
    pairing_paused: bool,
}

pub struct Background {
    path: PathBuf,
    preferences: Mutex<Preferences>,
    load_error: Mutex<Option<String>>,
    tray_available: AtomicBool,
    quitting: AtomicBool,
}

fn error(message: impl ToString) -> AppError {
    AppError::Controller(message.to_string())
}

#[cfg(windows)]
fn notify(app: &AppHandle, title: &str, body: &str) -> std::result::Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
fn notify(_app: &AppHandle, title: &str, body: &str) -> std::result::Result<(), String> {
    notify_rust::Notification::new()
        .summary(title)
        .body(body)
        .show()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn load(path: &Path) -> Result<Preferences> {
    match fs::File::open(path) {
        Ok(file) => {
            use std::io::Read;
            let mut bytes = Vec::new();
            file.take(16 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(error)?;
            if bytes.len() > 16 * 1024 {
                return Err(error("Background settings are too large"));
            }
            serde_json::from_slice(&bytes).map_err(error)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(e) => Err(error(e)),
    }
}

fn save(path: &Path, preferences: &Preferences) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Invalid settings path"))?;
    fs::create_dir_all(parent).map_err(error)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    serde_json::to_writer_pretty(&mut file, preferences).map_err(error)?;
    file.flush().map_err(error)?;
    file.as_file().sync_all().map_err(error)?;
    file.persist(path).map_err(error)?;
    Ok(())
}

impl Background {
    /// Persist explicit pairing choices independently of login and tray settings.
    pub(crate) fn remember_host(&self, address: Option<String>) -> Result<()> {
        let mut preferences = self.preferences.lock().map_err(error)?;
        let mut next = preferences.clone();
        next.pairing_paused = address.is_none();
        next.restore_address = address;
        if next.restore_address == preferences.restore_address
            && next.pairing_paused == preferences.pairing_paused
        {
            return Ok(());
        }
        save(&self.path, &next)?;
        *preferences = next;
        Ok(())
    }

    fn keep_running(&self) -> bool {
        self.tray_available.load(Ordering::Acquire)
            && self.preferences.lock().is_ok_and(|p| p.keep_running)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundStatus {
    launch_at_login: bool,
    keep_running: bool,
    start_in_tray: bool,
    tray_available: bool,
    settings_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackgroundOptions {
    launch_at_login: bool,
    keep_running: bool,
    start_in_tray: bool,
}

fn status(app: &AppHandle, background: &Background) -> Result<BackgroundStatus> {
    let preferences = background.preferences.lock().map_err(error)?;
    Ok(BackgroundStatus {
        launch_at_login: app.autolaunch().is_enabled().map_err(error)?,
        keep_running: preferences.keep_running,
        start_in_tray: preferences.start_in_tray,
        tray_available: background.tray_available.load(Ordering::Acquire),
        settings_error: background.load_error.lock().map_err(error)?.clone(),
    })
}

#[tauri::command]
pub fn background_get(
    app: AppHandle,
    state: tauri::State<'_, Background>,
) -> Result<BackgroundStatus> {
    status(&app, &state)
}

#[tauri::command]
pub async fn background_set(
    app: AppHandle,
    state: tauri::State<'_, Background>,
    devices: tauri::State<'_, DevicesState>,
    options: BackgroundOptions,
) -> Result<BackgroundStatus> {
    if options.start_in_tray && (!options.launch_at_login || !options.keep_running) {
        return Err(error(
            "Starting in the tray requires login startup and background operation",
        ));
    }
    if options.keep_running && !state.tray_available.load(Ordering::Acquire) {
        return Err(error("The system tray is unavailable on this desktop"));
    }
    let host = devices.host.lock().await;
    let mut preferences = state.preferences.lock().map_err(error)?;
    let old = preferences.clone();
    let next = Preferences {
        keep_running: options.keep_running,
        start_in_tray: options.start_in_tray,
        restore_address: host.address(),
        pairing_paused: old.pairing_paused,
    };
    let autolaunch = app.autolaunch();
    let was_enabled = autolaunch.is_enabled().map_err(error)?;
    if was_enabled != options.launch_at_login {
        if options.launch_at_login {
            autolaunch.enable().map_err(error)?;
        } else {
            autolaunch.disable().map_err(error)?;
        }
    }
    if let Err(save_error) = save(&state.path, &next) {
        if was_enabled != options.launch_at_login {
            let rollback = if was_enabled {
                autolaunch.enable()
            } else {
                autolaunch.disable()
            };
            if let Err(rollback_error) = rollback {
                return Err(error(format!(
                    "{save_error}; startup rollback failed: {rollback_error}"
                )));
            }
        }
        return Err(save_error);
    }
    *preferences = next;
    *state.load_error.lock().map_err(error)? = None;
    drop(preferences);
    drop(host);
    if old.keep_running != options.keep_running {
        tracing::info!(
            enabled = options.keep_running,
            "background operation changed"
        );
    }
    status(&app, &state)
}

pub(crate) fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main")
        && let Err(error) = window
            .show()
            .and_then(|()| window.unminimize())
            .and_then(|()| window.set_focus())
    {
        tracing::warn!(%error, "could not show Relay window");
    }
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<MenuItem<tauri::Wry>> {
    let status = MenuItem::with_id(app, "host-status", "Host stopped", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Relay", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop-host", "Stop hosting", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Relay", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &open, &stop, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("Relay tray icon".into()))?;
    TrayIconBuilder::with_id("relay")
        .icon(icon)
        .menu(&menu)
        .tooltip("Relay")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app),
            "stop-host" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let devices = app.state::<DevicesState>();
                    let mut host = devices.host.lock().await;
                    host.stop().await;
                    if let Err(error) = app.state::<Background>().remember_host(None) {
                        tracing::error!(%error, "could not clear host startup preference");
                    }
                });
            }
            "quit" => {
                app.state::<Background>()
                    .quitting
                    .store(true, Ordering::Release);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    // Quitting is not an explicit opt-out from future pairing.
                    app.state::<DevicesState>().host.lock().await.stop().await;
                    app.exit(0);
                });
            }
            _ => {}
        })
        .build(app)?;
    Ok(status)
}

fn pairing_address(preferences: &Preferences, saved: Option<String>) -> Option<String> {
    if preferences.pairing_paused {
        return None;
    }
    preferences
        .restore_address
        .clone()
        .or(saved)
        .or_else(|| Some(relay_agent::AgentConfig::default().bind_addr.to_string()))
}

pub fn setup(app: &mut tauri::App) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = default_data_dir(DataRole::Controller).join("background.json");
    let (preferences, load_error) = match load(&path) {
        Ok(preferences) => (preferences, None),
        Err(error) => {
            tracing::error!(%error, "could not load background settings");
            (Preferences::default(), Some(error.to_string()))
        }
    };
    // Resolve the intended bind once, before the maintenance worker can run.
    // Never fall back to a wildcard listener on corrupt preferences.
    let restore = if load_error.is_none() {
        pairing_address(
            &preferences,
            app.state::<super::connections::Connections>()
                .quick_host_address()?,
        )
    } else {
        None
    };
    let start_hidden = preferences.start_in_tray
        && preferences.keep_running
        && std::env::args().any(|arg| arg == "--relay-login");
    let tray = setup_tray(app);
    let tray_available = tray.is_ok();
    if let Err(error) = &tray {
        tracing::warn!(%error, "system tray unavailable");
    }
    app.manage(Background {
        path,
        preferences: Mutex::new(preferences),
        load_error: Mutex::new(load_error),
        tray_available: AtomicBool::new(tray_available),
        quitting: AtomicBool::new(false),
    });
    if start_hidden
        && tray_available
        && let Some(window) = app.get_webview_window("main")
        && let Err(error) = window.hide()
    {
        tracing::warn!(%error, "could not start Relay in the tray");
    }
    // Restore the in-memory intent before the UI or tray can stop it. A
    // delayed restore inside the worker could re-arm a host the user stopped.
    if let Some(address) = restore {
        let devices = app.state::<DevicesState>();
        tauri::async_runtime::block_on(async {
            if let Err(error) = devices.host.lock().await.restore(&address) {
                tracing::error!(%error, "could not restore the saved host address");
            }
        });
    }
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let devices = handle.state::<DevicesState>();
        let mut seen = HashSet::new();
        let mut connected = HashSet::new();
        let mut previous_status = String::new();
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        loop {
            interval.tick().await;
            let (address, requests) = {
                let mut host = devices.host.lock().await;
                host.maintain().await;
                (host.running_address(), host.pending_ids())
            };
            let label = address.as_ref().map_or_else(
                || "Host stopped".to_owned(),
                |address| format!("Hosting on {address}"),
            );
            if label != previous_status {
                if let Ok(status) = &tray
                    && let Err(error) = status.set_text(&label)
                {
                    tracing::warn!(%error, "could not update tray status");
                }
                previous_status = label;
            }
            let current: HashSet<_> = requests.into_iter().collect();
            for _ in current.difference(&seen) {
                if let Err(error) = notify(
                    &handle,
                    "Relay pairing request",
                    "Open Relay to review the incoming pairing request.",
                ) {
                    tracing::warn!(%error, "could not show pairing notification");
                }
            }
            seen = current;
            match handle.state::<Session>().connected_hosts() {
                Ok(sessions) => {
                    let next: HashSet<_> = sessions.into_iter().collect();
                    for _ in next.difference(&connected) {
                        if let Err(error) = notify(
                            &handle,
                            "Relay desktop session",
                            "A controller connected to a shared desktop.",
                        ) {
                            tracing::warn!(%error, "could not show session notification");
                        }
                    }
                    connected = next;
                }
                Err(error) => tracing::warn!(%error, "could not inspect incoming sessions"),
            }
        }
    });
    Ok(())
}

pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        let background = window.state::<Background>();
        if background.keep_running() && !background.quitting.load(Ordering::Acquire) {
            api.prevent_close();
            if let Err(error) = window.hide() {
                tracing::warn!(%error, "could not hide Relay window");
            }
        }
    }
}

pub fn shutdown(app: &AppHandle) {
    tauri::async_runtime::block_on(async {
        app.state::<DevicesState>().host.lock().await.stop().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stopping_a_restored_listener_clears_the_maintenance_intent() {
        let mut host = super::super::devices::HostState::default();
        host.restore("127.0.0.1:51820").unwrap();
        assert_eq!(host.address().as_deref(), Some("127.0.0.1:51820"));
        host.stop().await;
        assert!(host.address().is_none());
        host.maintain().await;
        assert!(host.running_address().is_none());
    }

    #[test]
    fn pairing_uses_saved_binding_and_respects_pause_without_login_startup() {
        let mut prefs = Preferences::default();
        assert_eq!(
            pairing_address(&prefs, None).unwrap(),
            relay_agent::AgentConfig::default().bind_addr.to_string()
        );
        let saved = Some("127.0.0.1:52200".to_string());
        assert_eq!(pairing_address(&prefs, saved.clone()), saved);
        prefs.restore_address = Some("127.0.0.1:53200".into());
        assert_eq!(
            pairing_address(&prefs, saved.clone()),
            prefs.restore_address
        );
        prefs.pairing_paused = true;
        assert!(pairing_address(&prefs, saved).is_none());
        assert!(!prefs.keep_running);
    }

    #[test]
    fn preferences_round_trip_and_reject_corrupt_or_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("background.json");
        assert!(!load(&path).unwrap().keep_running);
        let preferences = Preferences {
            keep_running: true,
            start_in_tray: true,
            restore_address: Some("0.0.0.0:51820".into()),
            pairing_paused: false,
        };
        save(&path, &preferences).unwrap();
        assert_eq!(
            load(&path).unwrap().restore_address,
            preferences.restore_address
        );
        fs::write(&path, b"invalid").unwrap();
        assert!(load(&path).is_err());
        fs::write(&path, vec![b' '; 16 * 1024 + 1]).unwrap();
        assert!(load(&path).is_err());
    }
}
