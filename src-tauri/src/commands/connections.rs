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
use tauri::{Manager, State};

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
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            version: 1,
            requests: Vec::new(),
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
                    && r.display == request.display
                    && (request.host || r.peer == request.peer))
            });
            stored.requests.push(request);
        })
    }

    pub(crate) fn forget_host(&self, peer: Option<&str>, display: Option<&str>) -> Result<()> {
        self.change(|stored| {
            stored.requests.retain(|r| {
                !(r.host
                    && peer.is_none_or(|p| p == r.peer)
                    && display.is_none_or(|d| d == r.display))
            })
        })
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
            if let Err(e) = sessions.start_request(request.clone())
                && let Ok(mut errors) = self.restore_errors.lock()
            {
                errors.push(format!(
                    "Could not restore access to {}: {e}",
                    request.display
                ));
            }
        }
    }

    fn request(&self, peer: &str, display: &str, host: bool) -> Result<Request> {
        self.stored
            .lock()
            .map_err(error)?
            .requests
            .iter()
            .find(|r| r.peer == peer && r.display == display && r.host == host)
            .cloned()
            .ok_or_else(|| error("Saved connection no longer exists"))
    }
}

#[tauri::command]
pub fn connections_list(connections: State<'_, Connections>) -> Result<ConnectionList> {
    let stored = connections.stored.lock().map_err(error)?;
    let mut errors = connections.restore_errors.lock().map_err(error)?.clone();
    errors.extend(connections.load_error.iter().cloned());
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
                host: r.host,
                address: r.address.to_string(),
            })
            .collect(),
        errors,
    })
}

#[tauri::command]
pub fn connection_reconnect(
    connections: State<'_, Connections>,
    sessions: State<'_, Session>,
    devices: State<'_, super::devices::DevicesState>,
    peer: String,
    display: String,
) -> Result<()> {
    let mut request = connections.request(&peer, &display, false)?;
    if request.internet.is_none()
        && let Some(address) = devices.current_lan_address(&peer)
        && !address.ip().is_unspecified()
    {
        // Discovery supplies the current IP. Preserve the explicitly chosen
        // desktop port and authenticate the peer using its saved certificate.
        request.address.set_ip(address.ip());
    }
    sessions.start_request(request)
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
        connections.forget_host(Some(&peer), Some(&display))?;
        sessions.stop_host_if_present(&peer, &display)?;
        return Ok(());
    }
    connections.change(|stored| {
        stored
            .requests
            .retain(|r| r.host || r.peer != peer || r.display != display)
    })
}

pub fn setup(app: &mut tauri::App) {
    app.state::<Connections>()
        .restore(app.state::<Session>().inner());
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
        connections.remember(request(true)).unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(saved.requests.len(), 1);
        assert!(saved.requests[0].keep_available);
        connections
            .forget_host(Some(&"b".repeat(64)), Some("display-1"))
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
