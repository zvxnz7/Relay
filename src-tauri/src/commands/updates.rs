//! Signed desktop updates. Network access is enabled only in configured release builds.
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use relay_identity::{DataRole, default_data_dir};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

use super::{devices::DevicesState, management::TerminalState, session::Session};
use crate::{AppError, Result};

const REPOSITORY: Option<&str> = option_env!("RELAY_UPDATE_REPOSITORY");
const PUBLIC_KEY: Option<&str> = option_env!("RELAY_UPDATE_PUBLIC_KEY");
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_PREFERENCES: u64 = 4096;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Preferences {
    automatic: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self { automatic: true }
    }
}

fn error(message: impl ToString) -> AppError {
    AppError::Controller(message.to_string())
}

fn valid_repository(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    let owner_ok = !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-');
    let repo_ok = !repo.is_empty()
        && repo.len() <= 100
        && repo != "."
        && repo != ".."
        && repo
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'));
    owner_ok && repo_ok
}

fn valid_public_key(value: &str) -> bool {
    let Ok(decoded) = STANDARD.decode(value.trim()) else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(&decoded) else {
        return false;
    };
    let mut lines = text.lines();
    lines
        .next()
        .is_some_and(|line| line.starts_with("untrusted comment:"))
        && lines
            .next()
            .is_some_and(|line| STANDARD.decode(line).is_ok_and(|key| key.len() == 42))
        && lines.next().is_none()
}

fn feed() -> Option<(&'static str, &'static str)> {
    let repo = REPOSITORY?.trim();
    let key = PUBLIC_KEY?.trim();
    (valid_repository(repo) && valid_public_key(key)).then_some((repo, key))
}

fn trusted_asset(url: &Url, repo: &str) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .path()
            .starts_with(&format!("/{repo}/releases/download/"))
        && url.query().is_none()
        && url.fragment().is_none()
}

fn load_preferences(path: &Path) -> Result<Preferences> {
    match fs::File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(MAX_PREFERENCES + 1)
                .read_to_end(&mut bytes)
                .map_err(error)?;
            if bytes.len() as u64 > MAX_PREFERENCES {
                return Err(error("Update preferences are too large"));
            }
            serde_json::from_slice(&bytes).map_err(error)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(e) => Err(error(e)),
    }
}

fn save_preferences(path: &Path, preferences: Preferences) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Invalid update settings path"))?;
    fs::create_dir_all(parent).map_err(error)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    serde_json::to_writer(&mut file, &preferences).map_err(error)?;
    file.flush().map_err(error)?;
    file.as_file().sync_all().map_err(error)?;
    file.persist(path).map_err(error)?;
    Ok(())
}

struct Pending {
    update: Update,
    bytes: Vec<u8>,
}

struct Inner {
    preferences: Preferences,
    phase: &'static str,
    version: Option<String>,
    failure: Option<String>,
    pending: Option<Pending>,
}

pub struct Updates {
    path: PathBuf,
    inner: Mutex<Inner>,
    checking: tokio::sync::Mutex<()>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    configured: bool,
    reason: Option<String>,
    automatic: bool,
    phase: &'static str,
    version: Option<String>,
    failure: Option<String>,
}

impl Updates {
    pub fn new() -> Self {
        let path = default_data_dir(DataRole::Controller).join("updates.json");
        let (preferences, failure) = match load_preferences(&path) {
            Ok(value) => (value, None),
            Err(e) => (Preferences { automatic: false }, Some(e.to_string())),
        };
        Self {
            path,
            inner: Mutex::new(Inner {
                preferences,
                phase: "idle",
                version: None,
                failure,
                pending: None,
            }),
            checking: tokio::sync::Mutex::new(()),
        }
    }

    fn status(&self, app: &AppHandle) -> Result<UpdateStatus> {
        let reason = unavailable(app);
        let inner = self.inner.lock().map_err(error)?;
        Ok(UpdateStatus {
            configured: reason.is_none(),
            reason,
            automatic: inner.preferences.automatic,
            phase: inner.phase,
            version: inner.version.clone(),
            failure: inner.failure.clone(),
        })
    }

    fn notify(&self, app: &AppHandle) {
        if let Ok(status) = self.status(app)
            && let Err(e) = app.emit("update-status", status)
        {
            tracing::warn!(%e, "Could not publish update status");
        }
    }
}

fn unavailable(app: &AppHandle) -> Option<String> {
    if cfg!(debug_assertions) {
        return Some("Updates are available in configured release builds.".into());
    }
    if feed().is_none() {
        return Some("This build has no signed update channel configured.".into());
    }
    #[cfg(target_os = "linux")]
    if app.env().appimage.is_none() {
        return Some("In-app updates require the AppImage distribution on Linux.".into());
    }
    let _ = app;
    None
}

async fn check_and_download(app: &AppHandle) -> Result<()> {
    let updates = app.state::<Updates>();
    let _check = updates
        .checking
        .try_lock()
        .map_err(|_| error("An update check is already running"))?;
    if let Some(reason) = unavailable(app) {
        return Err(error(reason));
    }
    let (repo, key) = feed().ok_or_else(|| error("Update channel is not configured"))?;
    {
        let mut inner = updates.inner.lock().map_err(error)?;
        if inner.pending.is_some() {
            return Ok(());
        }
        inner.phase = "checking";
        inner.failure = None;
    }
    updates.notify(app);
    let result: Result<Option<Pending>> = async {
        let endpoint = Url::parse(&format!(
            "https://github.com/{repo}/releases/latest/download/latest.json"
        ))
        .map_err(error)?;
        let updater = app
            .updater_builder()
            .pubkey(key)
            .endpoints(vec![endpoint])
            .map_err(error)?
            .timeout(Duration::from_secs(180))
            .build()
            .map_err(error)?;
        let Some(update) = updater.check().await.map_err(error)? else {
            return Ok(None);
        };
        if !trusted_asset(&update.download_url, repo) {
            return Err(error(
                "The update asset is outside the configured GitHub release repository",
            ));
        }
        {
            let mut inner = updates.inner.lock().map_err(error)?;
            inner.phase = "downloading";
            inner.version = Some(update.version.clone());
        }
        updates.notify(app);
        let bytes = update.download(|_, _| {}, || {}).await.map_err(error)?;
        Ok(Some(Pending { update, bytes }))
    }
    .await;
    {
        let mut inner = updates.inner.lock().map_err(error)?;
        match result {
            Ok(Some(pending)) => {
                inner.phase = "ready";
                inner.version = Some(pending.update.version.clone());
                inner.pending = Some(pending);
            }
            Ok(None) => {
                inner.phase = "current";
                inner.version = None;
            }
            Err(e) => {
                inner.phase = "error";
                inner.failure = Some(e.to_string());
                drop(inner);
                updates.notify(app);
                return Err(e);
            }
        }
    }
    updates.notify(app);
    Ok(())
}

/// Check periodically and verify downloads before offering installation.
pub fn setup(app: &mut tauri::App) {
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            let updates = handle.state::<Updates>();
            let automatic = updates
                .inner
                .lock()
                .is_ok_and(|inner| inner.preferences.automatic);
            if automatic
                && unavailable(&handle).is_none()
                && let Err(e) = check_and_download(&handle).await
            {
                tracing::warn!(%e, "Automatic update check failed");
            }
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

#[tauri::command]
pub fn updates_get(app: AppHandle, updates: State<'_, Updates>) -> Result<UpdateStatus> {
    updates.status(&app)
}

#[tauri::command]
pub fn updates_automatic(
    app: AppHandle,
    updates: State<'_, Updates>,
    automatic: bool,
) -> Result<UpdateStatus> {
    {
        let mut inner = updates.inner.lock().map_err(error)?;
        let preferences = Preferences { automatic };
        save_preferences(&updates.path, preferences)?;
        inner.preferences = preferences;
    }
    updates.notify(&app);
    if automatic && unavailable(&app).is_none() {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = check_and_download(&handle).await {
                tracing::warn!(%e, "Update check after enabling automation failed");
            }
        });
    }
    updates.status(&app)
}

#[tauri::command]
pub async fn updates_check(app: AppHandle) -> Result<UpdateStatus> {
    check_and_download(&app).await?;
    app.state::<Updates>().status(&app)
}

#[tauri::command]
pub async fn updates_install(
    app: AppHandle,
    updates: State<'_, Updates>,
    sessions: State<'_, Session>,
    devices: State<'_, DevicesState>,
    terminals: State<'_, TerminalState>,
) -> Result<()> {
    if let Some(reason) = unavailable(&app) {
        return Err(error(reason));
    }
    if sessions.has_active()?
        || terminals.has_active().await
        || devices.host.lock().await.running_address().is_some()
    {
        return Err(error(
            "Stop desktop sessions, terminals and the pairing host before installing an update",
        ));
    }
    let pending = updates
        .inner
        .lock()
        .map_err(error)?
        .pending
        .take()
        .ok_or_else(|| error("No verified update is ready"))?;
    if let Err(e) = pending.update.install(&pending.bytes) {
        let mut inner = updates.inner.lock().map_err(error)?;
        inner.phase = "ready";
        inner.failure = Some(e.to_string());
        inner.pending = Some(pending);
        drop(inner);
        updates.notify(&app);
        return Err(error(e));
    }
    #[cfg(target_os = "linux")]
    app.restart();
    #[cfg(not(target_os = "linux"))]
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_and_asset_are_constrained() {
        assert!(valid_repository("owner/relay-app"));
        for value in [
            "../repo",
            "owner/..",
            "owner/repo/other",
            "owner/repo?x",
            "-owner/repo",
        ] {
            assert!(!valid_repository(value), "{value}");
        }
        let url = Url::parse("https://github.com/owner/relay-app/releases/download/v1/Relay.exe")
            .unwrap();
        assert!(trusted_asset(&url, "owner/relay-app"));
        for value in [
            "http://github.com/owner/relay-app/releases/download/v1/Relay.exe",
            "https://github.com.evil.test/owner/relay-app/releases/download/v1/Relay.exe",
            "https://github.com/owner/other/releases/download/v1/Relay.exe",
            "https://user@github.com/owner/relay-app/releases/download/v1/Relay.exe",
        ] {
            assert!(!trusted_asset(
                &Url::parse(value).unwrap(),
                "owner/relay-app"
            ));
        }
    }

    #[test]
    fn preferences_round_trip_and_reject_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updates.json");
        assert!(load_preferences(&path).unwrap().automatic);
        save_preferences(&path, Preferences { automatic: false }).unwrap();
        assert!(!load_preferences(&path).unwrap().automatic);
        fs::write(&path, vec![b'x'; MAX_PREFERENCES as usize + 1]).unwrap();
        assert!(load_preferences(&path).is_err());
        fs::write(&path, b"{\"automatic\":true,\"unknown\":1}").unwrap();
        assert!(load_preferences(&path).is_err());
    }

    #[test]
    fn public_key_must_be_a_minisign_public_key() {
        let encoded = format!(
            "untrusted comment: public key\n{}\n",
            STANDARD.encode([1u8; 42])
        );
        assert!(valid_public_key(&STANDARD.encode(encoded)));
        assert!(!valid_public_key("not a key"));
        assert!(!valid_public_key(&STANDARD.encode("private key")));
    }
}
