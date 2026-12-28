//! Optional, authenticated discovery of locally approved desktop screens.
use super::{Request, Result};
use relay_protocol::{Message, message::DesktopScreen};
use serde::Deserialize;
use std::{collections::BTreeSet, io::Read, net::SocketAddr, path::Path, time::Duration};

const MAX_FILE: u64 = 128 * 1024;
const MAX_SCREENS: usize = 16;

/// Projection of the desktop application's saved connections. Only host entries
/// for the authenticated controller can appear in the response.
#[derive(Deserialize)]
struct SavedConnections {
    version: u8,
    requests: Vec<Request>,
}

fn load(path: &Path) -> Result<Vec<Request>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Saved connections are too large".into());
    }
    let saved: SavedConnections = serde_json::from_slice(&bytes)?;
    if saved.version != 1 || saved.requests.len() > 32 {
        return Err("Invalid saved connections".into());
    }
    Ok(saved.requests)
}

fn screens_for(
    requests: &[Request],
    peer: &str,
    resolve: impl Fn(&str) -> Option<String>,
) -> Result<Vec<DesktopScreen>> {
    let mut ports = BTreeSet::new();
    let mut screens = Vec::new();
    for request in requests
        .iter()
        .filter(|r| r.host && r.keep_available && r.peer == peer)
    {
        let port = request.address.port();
        let Some(label) = resolve(&request.display) else {
            continue;
        };
        if port == 0
            || !ports.insert(port)
            || label.is_empty()
            || label.len() > 256
            || label.chars().any(char::is_control)
        {
            return Err("Invalid saved desktop screen".into());
        }
        screens.push(DesktopScreen { label, port });
        if screens.len() > MAX_SCREENS {
            return Err("Too many shared screens".into());
        }
    }
    screens.sort_by_key(|screen| screen.port);
    Ok(screens)
}

/// Read only screens that the local user chose to keep available to this peer.
pub fn available(agent_directory: &Path, peer: &str) -> Result<Vec<DesktopScreen>> {
    // Only the desktop application's sibling controller directory can hold
    // grants. Standalone agents with custom data directories have no catalog.
    if agent_directory.file_name().and_then(|name| name.to_str()) != Some("agent") {
        return Ok(Vec::new());
    }
    let Some(base) = agent_directory.parent() else {
        return Ok(Vec::new());
    };
    let requests = load(&base.join("controller").join("connections.json"))?;
    if !requests
        .iter()
        .any(|r| r.host && r.keep_available && r.peer == peer)
    {
        return Ok(Vec::new());
    }
    let displays = relay_media::enumerate_displays()?;
    screens_for(&requests, peer, |key| {
        let mut matches = displays.iter().filter(|display| {
            display.id.0 == key
                || relay_media::display_persistence_key(display).is_ok_and(|saved| saved == key)
        });
        let display = matches.next()?;
        matches.next().is_none().then(|| display.name.clone())
    })
}

/// Query a paired host over its pinned agent connection.
pub async fn fetch(
    directory: &Path,
    peer: &str,
    address: SocketAddr,
) -> Result<Vec<DesktopScreen>> {
    let mut connection = crate::management::connect(directory, peer, address).await?;
    connection
        .session
        .send(&Message::DesktopCatalogRequest)
        .await?;
    let reply = tokio::time::timeout(Duration::from_secs(8), connection.session.recv()).await??;
    match reply {
        Message::DesktopCatalog { screens } if screens.len() <= MAX_SCREENS => {
            let mut ports = BTreeSet::new();
            if screens.iter().any(|s| {
                s.port == 0
                    || !ports.insert(s.port)
                    || s.label.is_empty()
                    || s.label.len() > 256
                    || s.label.chars().any(char::is_control)
            }) {
                return Err("Invalid desktop catalog".into());
            }
            Ok(screens)
        }
        Message::Error { message, .. } => Err(message.into()),
        _ => Err("This host does not support shared screen discovery".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_identity::DeviceIdentity;
    use relay_pairing::{TrustStore, TrustedDevice};

    fn pair(store: &TrustStore, identity: &DeviceIdentity) {
        store
            .add(TrustedDevice {
                device_id: identity.device_id().into(),
                name: "Catalog test".into(),
                os: std::env::consts::OS.into(),
                tls_cert_pem: identity.cert_pem().into(),
                endpoint_hint: None,
                manual_endpoint: false,
                paired_at_ms: 0,
                protocol_version: relay_protocol::PROTOCOL_VERSION,
            })
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn catalog_requires_a_pinned_pair_and_an_interactive_agent() {
        let root = tempfile::tempdir().unwrap();
        let agent_dir = root.path().join("agent");
        let client_dir = root.path().join("client");
        let stranger_dir = root.path().join("stranger");
        let agent = DeviceIdentity::load_or_create(&agent_dir).unwrap();
        let client = DeviceIdentity::load_or_create(&client_dir).unwrap();
        DeviceIdentity::load_or_create(&stranger_dir).unwrap();
        let agent_trust = TrustStore::open(TrustStore::in_directory(&agent_dir)).unwrap();
        let client_trust = TrustStore::open(TrustStore::in_directory(&client_dir)).unwrap();
        let stranger_trust = TrustStore::open(TrustStore::in_directory(&stranger_dir)).unwrap();
        pair(&agent_trust, &client);
        pair(&client_trust, &agent);
        pair(&stranger_trust, &agent);
        let config = crate::AgentConfig {
            data_dir: agent_dir,
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        };
        let host = crate::AgentRuntime::start(config.clone()).await.unwrap();
        assert!(
            fetch(&client_dir, agent.device_id(), host.local_addr())
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            fetch(&stranger_dir, agent.device_id(), host.local_addr())
                .await
                .is_err()
        );
        host.shutdown().await;
        let host = crate::AgentRuntime::start_restricted(config).await.unwrap();
        assert!(
            fetch(&client_dir, agent.device_id(), host.local_addr())
                .await
                .is_err()
        );
        host.shutdown().await;
    }

    fn request(host: bool, peer: &str, port: u16) -> Request {
        serde_json::from_value(serde_json::json!({
            "host": host, "keepAvailable": true, "address": format!("0.0.0.0:{port}"),
            "peer": peer, "display": format!("display-{port}"), "control": true,
            "clipboard": false, "files": false
        }))
        .unwrap()
    }

    #[test]
    fn only_explicitly_saved_screens_for_the_authenticated_peer_are_listed() {
        let mut paused = request(true, "alice", 51823);
        paused.keep_available = false;
        let requests = [
            request(true, "alice", 51822),
            request(true, "bob", 51821),
            request(false, "alice", 51824),
            paused,
        ];
        let screens = screens_for(&requests, "alice", |key| Some(key.into())).unwrap();
        assert_eq!(
            screens,
            vec![DesktopScreen {
                label: "display-51822".into(),
                port: 51822
            }]
        );
        assert!(
            screens_for(&requests, "alice", |_| None)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn duplicate_ports_and_invalid_files_are_rejected() {
        let requests = [request(true, "alice", 51821), request(true, "alice", 51821)];
        assert!(screens_for(&requests, "alice", |key| Some(key.into())).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        assert!(load(&path).unwrap().is_empty());
        std::fs::write(&path, b"{\"version\":2,\"requests\":[]}").unwrap();
        assert!(load(&path).is_err());
    }
}
