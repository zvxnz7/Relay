//! Opt-in peer connectivity through a user-operated iroh relay.
//!
//! The tunnel forwards the existing Relay QUIC packets. Its ticket only
//! identifies a network path. The inner Relay handshake still authenticates
//! both devices and checks the host's grants.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use iroh::{
    Endpoint, EndpointAddr, RelayMap, RelayMode, RelayProtocolVersion, RelayUrl, SecretKey,
    Watcher,
    endpoint::{Connection, presets},
};
use serde::{Deserialize, Serialize};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ALPN: &[u8] = b"relay/udp-tunnel/1";
const PREFIX: &str = "relay1.";
const MAX_TICKET: usize = 8192;
const MAX_PACKET: usize = 2048;
const HEADER: usize = 10;
const MAX_PARTS: usize = 4;
const MAX_PENDING: usize = 64;

/// User-selected relay configuration. No public relay or address service is
/// configured automatically.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InternetConfig {
    /// HTTPS URL of a self-hosted iroh relay.
    pub relay_url: String,
    /// A host's routing ticket, supplied by the controller.
    #[serde(default)]
    pub ticket: String,
    /// Optional shared access token for the self-hosted relay.
    #[serde(default)]
    pub relay_token: Option<String>,
}

/// Measured path information for the outer connection.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathStats {
    /// Direct, relay or connecting.
    pub kind: String,
    /// Selected path RTT, when available.
    pub rtt_ms: Option<u64>,
    /// Bytes forwarded to the remote endpoint in the last second.
    pub upload_bytes_per_second: u64,
    /// Bytes delivered to the local endpoint in the last second.
    pub download_bytes_per_second: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    version: u8,
    addr: EndpointAddr,
}

fn relay_url(value: &str) -> Result<RelayUrl> {
    // Validate before constructing RelayUrl, which may log its input when
    // normalizing a path. Never pass embedded credentials to that constructor.
    let url: url::Url = value.parse().map_err(|_| "Invalid relay URL")?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err("The self-hosted relay must use HTTPS".into());
    }
    // Tokens belong in the separate, non-persisted token field. URLs are
    // included in routing tickets and saved connection settings.
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Relay URLs must not contain credentials, query strings or fragments".into());
    }
    Ok(url.into())
}

/// Validate a relay URL before storing it in a saved connection.
pub fn validate_relay_url(value: &str) -> Result<()> {
    relay_url(value).map(drop)
}

fn ticket_for(addr: EndpointAddr) -> Result<String> {
    let bytes = serde_json::to_vec(&Ticket { version: 1, addr })?;
    let ticket = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    if ticket.len() > MAX_TICKET {
        return Err("The connection ticket is too large".into());
    }
    Ok(ticket)
}

fn parse_ticket(value: &str, relay: &RelayUrl) -> Result<EndpointAddr> {
    if value.len() > MAX_TICKET {
        return Err("The connection ticket is too large".into());
    }
    let encoded = value
        .strip_prefix(PREFIX)
        .ok_or("Invalid connection ticket")?;
    let ticket: Ticket = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded)?)?;
    let relays: Vec<_> = ticket.addr.relay_urls().collect();
    if ticket.version != 1
        || relays != [relay]
        || ticket.addr.ip_addrs().count() > 32
        || ticket
            .addr
            .addrs
            .iter()
            .any(|addr| !addr.is_ip() && !addr.is_relay())
    {
        return Err("The ticket does not match the configured relay".into());
    }
    Ok(ticket.addr)
}

// Routing keys are independent of the pinned Relay TLS identity. Each local
// listener gets its own key because iroh permits only one endpoint per key.
fn route_key(directory: &Path, port: u16) -> Result<SecretKey> {
    use fs2::FileExt as _;

    fs::create_dir_all(directory)?;
    let path = directory.join(format!("iroh-route-{port}.key"));
    let lock_path = directory.join(format!("iroh-route-{port}.lock"));
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.lock_exclusive()?;

    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return Err("The saved routing key is not a regular file".into());
            }
            relay_identity::restrict_private_file(&path)?;
            let mut bytes = Zeroizing::new(Vec::new());
            fs::File::open(&path)?.take(33).read_to_end(&mut bytes)?;
            let bytes: &[u8; 32] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| "The saved routing key has an invalid length")?;
            Ok(SecretKey::from_bytes(bytes))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            let bytes = Zeroizing::new(key.to_bytes());
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            relay_identity::restrict_private_file(file.path())?;
            file.write_all(bytes.as_ref())?;
            file.as_file().sync_all()?;
            file.persist_noclobber(path)?;
            Ok(key)
        }
        Err(error) => Err(error.into()),
    }
}

fn endpoint_builder(
    relay: Option<(RelayUrl, Option<String>)>,
    key: Option<SecretKey>,
) -> Result<iroh::endpoint::Builder> {
    let mode = match relay {
        None => RelayMode::Disabled,
        Some((url, token)) => {
            let map = RelayMap::from_iter([url]);
            let map = if let Some(token) = token {
                if token.is_empty()
                    || token.len() > 256
                    || !token.bytes().all(|b| b.is_ascii_graphic())
                {
                    return Err("Invalid relay access token".into());
                }
                map.with_auth_token(token)
            } else {
                map
            };
            RelayMode::Custom(map)
        }
    };
    let mut builder = Endpoint::builder(presets::Minimal);
    if let Some(key) = key {
        builder = builder.secret_key(key);
    }
    Ok(builder
        .relay_mode(mode)
        .min_relay_protocol_version(RelayProtocolVersion::V3)
        .alpns(vec![ALPN.to_vec()]))
}

async fn endpoint(
    relay: Option<(RelayUrl, Option<String>)>,
    key: Option<SecretKey>,
) -> Result<Endpoint> {
    Ok(endpoint_builder(relay, key)?.bind().await?)
}

fn loopback(addr: SocketAddr) -> Result<()> {
    if addr.ip() != Ipv4Addr::LOCALHOST || addr.port() == 0 {
        return Err("The inner Relay endpoint must bind to 127.0.0.1".into());
    }
    Ok(())
}

/// Keeps an incoming tunnel listener alive.
pub struct Hosted {
    ticket: String,
    stats: watch::Receiver<PathStats>,
    worker: JoinHandle<()>,
    endpoint: Endpoint,
}

impl Hosted {
    /// Start a listener for encrypted Relay packets on the local endpoint.
    ///
    /// A persistent directory keeps the routing identity stable across host
    /// restarts. A one-use host may pass None to use an ephemeral key.
    pub async fn start(
        url: &str,
        token: Option<&str>,
        local: SocketAddr,
        directory: Option<&Path>,
    ) -> Result<Self> {
        loopback(local)?;
        let url = relay_url(url)?;
        let key = directory
            .map(|dir| route_key(dir, local.port()))
            .transpose()?;
        let endpoint = endpoint(Some((url, token.map(str::to_owned))), key).await?;
        if tokio::time::timeout(Duration::from_secs(30), endpoint.online())
            .await
            .is_err()
        {
            let statuses = endpoint.home_relay_status().get();
            let message = if statuses
                .iter()
                .any(|status| status.auth_denied_reason().is_some())
            {
                "Relay authentication was denied. Check the relay access token."
            } else if statuses
                .iter()
                .any(|status| status.is_protocol_incompatible())
            {
                "The relay does not support the required protocol version."
            } else {
                "The self-hosted relay did not become available. Check its HTTPS address and network access."
            };
            endpoint.close().await;
            return Err(message.into());
        }
        let ticket = ticket_for(endpoint.addr())?;
        Ok(Self::serve(endpoint, local, ticket))
    }

    fn serve(endpoint: Endpoint, local: SocketAddr, ticket: String) -> Self {
        let owned_endpoint = endpoint.clone();
        let (stats_tx, stats) = watch::channel(PathStats::default());
        let worker = tokio::spawn(async move {
            let mut active = JoinSet::new();
            loop {
                tokio::select! {
                    incoming = endpoint.accept(), if active.len() < 4 => {
                        let Some(incoming) = incoming else { break };
                        let stats = stats_tx.clone();
                        active.spawn(async move {
                            let connection = tokio::time::timeout(Duration::from_secs(10), async { incoming.await }).await;
                            match connection {
                                Ok(Ok(connection)) => {
                                    if let Err(error) = bridge(connection, local, stats).await {
                                        tracing::debug!(%error, "Incoming tunnel ended");
                                    }
                                }
                                _ => tracing::debug!("Incoming tunnel handshake failed"),
                            }
                        });
                    }
                    _ = active.join_next(), if !active.is_empty() => {}
                }
            }
        });
        Self {
            ticket,
            stats,
            worker,
            endpoint: owned_endpoint,
        }
    }

    /// Routing ticket to share through a trusted channel.
    #[must_use]
    pub fn ticket(&self) -> &str {
        &self.ticket
    }

    /// Current measured path.
    #[must_use]
    pub fn stats(&self) -> PathStats {
        self.stats.borrow().clone()
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        self.worker.abort();
        close_endpoint(self.endpoint.clone());
    }
}

/// Keeps an outgoing tunnel and its local UDP proxy alive.
pub struct Tunnel {
    local: SocketAddr,
    stats: watch::Receiver<PathStats>,
    worker: JoinHandle<()>,
    endpoint: Endpoint,
}

impl Tunnel {
    /// Connect to a host ticket and return the loopback address for the inner
    /// Relay transport. The host certificate must still be verified there.
    pub async fn connect(config: &InternetConfig, local: SocketAddr) -> Result<Self> {
        loopback(local)?;
        Self::open(config, Some(local)).await
    }

    /// Connect a local controller whose ephemeral UDP port is not known in
    /// advance. Only IPv4 loopback packets can enter the proxy.
    pub async fn connect_dynamic(config: &InternetConfig) -> Result<Self> {
        let url = relay_url(&config.relay_url)?;
        let addr = parse_ticket(&config.ticket, &url)?;
        let endpoint = endpoint(Some((url, config.relay_token.clone())), None).await?;
        Self::serve_dynamic(endpoint, addr).await
    }

    async fn serve_dynamic(endpoint: Endpoint, addr: EndpointAddr) -> Result<Self> {
        let socket = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?);
        let local = socket.local_addr()?;
        let (stats_tx, stats) = watch::channel(PathStats::default());
        let owned_endpoint = endpoint.clone();
        let worker = tokio::spawn(async move {
            let mut workers = JoinSet::new();
            let mut clients: HashMap<SocketAddr, mpsc::Sender<Bytes>> = HashMap::new();
            let mut packet = [0u8; MAX_PACKET + 1];
            loop {
                tokio::select! {
                    incoming = socket.recv_from(&mut packet) => {
                        let Ok((length, source)) = incoming else { break };
                        if !source.ip().is_loopback() || length == 0 || length > MAX_PACKET { continue; }
                        clients.retain(|_, sender| !sender.is_closed());
                        if !clients.contains_key(&source) {
                            if clients.len() >= 16 { continue; }
                            let (tx, rx) = mpsc::channel(32);
                            clients.insert(source, tx);
                            let endpoint = endpoint.clone();
                            let addr = addr.clone();
                            let socket = Arc::clone(&socket);
                            let stats = stats_tx.clone();
                            workers.spawn(async move {
                                if let Err(error) = dynamic_bridge(endpoint, addr, socket, source, rx, stats).await {
                                    tracing::debug!(%error, "Local tunnel connection ended");
                                }
                            });
                        }
                        if let Some(sender) = clients.get(&source) {
                            let _ = sender.try_send(Bytes::copy_from_slice(&packet[..length]));
                        }
                    }
                    _ = workers.join_next(), if !workers.is_empty() => {}
                }
            }
        });
        Ok(Self {
            local,
            stats,
            worker,
            endpoint: owned_endpoint,
        })
    }

    async fn open(config: &InternetConfig, local: Option<SocketAddr>) -> Result<Self> {
        let url = relay_url(&config.relay_url)?;
        let addr = parse_ticket(&config.ticket, &url)?;
        let endpoint = endpoint(Some((url, config.relay_token.clone())), None).await?;
        let connection =
            tokio::time::timeout(Duration::from_secs(20), endpoint.connect(addr, ALPN))
                .await
                .map_err(|_| "The peer tunnel connection timed out")??;
        Self::from_connection(endpoint, connection, local).await
    }

    async fn from_connection(
        endpoint: Endpoint,
        connection: Connection,
        local: Option<SocketAddr>,
    ) -> Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let proxy = socket.local_addr()?;
        let (stats_tx, stats) = watch::channel(PathStats::default());
        let owned_endpoint = endpoint.clone();
        let worker = tokio::spawn(async move {
            if let Err(error) = bridge_socket(socket, connection, local, stats_tx).await {
                tracing::debug!(%error, "Outgoing tunnel ended");
            }
            endpoint.close().await;
        });
        Ok(Self {
            local: proxy,
            stats,
            worker,
            endpoint: owned_endpoint,
        })
    }

    /// Address to pass to the existing pinned Relay transport.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.local
    }

    /// Current measured path.
    #[must_use]
    pub fn stats(&self) -> PathStats {
        self.stats.borrow().clone()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.worker.abort();
        close_endpoint(self.endpoint.clone());
    }
}

fn close_endpoint(endpoint: Endpoint) {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            endpoint.close().await;
        });
    }
}

async fn bridge(
    connection: Connection,
    local: SocketAddr,
    stats: watch::Sender<PathStats>,
) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    bridge_socket(socket, connection, Some(local), stats).await
}

async fn bridge_socket(
    socket: UdpSocket,
    connection: Connection,
    mut local: Option<SocketAddr>,
    stats: watch::Sender<PathStats>,
) -> Result<()> {
    let mut buffer = [0u8; MAX_PACKET + 1];
    let mut pending = Assembler::default();
    let mut sequence = 0u64;
    let dynamic = local.is_none();
    let mut retired = Vec::new();
    let mut uploaded = 0u64;
    let mut downloaded = 0u64;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            incoming = socket.recv_from(&mut buffer) => {
                let (length, source) = incoming?;
                if length == 0 || length > MAX_PACKET { continue; }
                if Some(source) != local {
                    if !dynamic || source.ip() != Ipv4Addr::LOCALHOST || retired.contains(&source) {
                        continue;
                    }
                    // A new QUIC Initial may replace the local controller
                    // after pairing or reconnecting. Retire its old port.
                    if local.is_some() && buffer[0] & 0xf0 != 0xc0 { continue; }
                    if let Some(previous) = local.replace(source) {
                        if retired.len() >= 16 { retired.remove(0); }
                        retired.push(previous);
                    }
                }
                let Some(max) = connection.max_datagram_size() else { return Err("Peer datagrams unavailable".into()) };
                let Some(chunk) = max.checked_sub(HEADER) else { return Err("Peer datagrams too small".into()) };
                if chunk == 0 || length.div_ceil(chunk) > MAX_PARTS { continue; }
                sequence = sequence.wrapping_add(1);
                let count = length.div_ceil(chunk) as u8;
                for (index, part) in buffer[..length].chunks(chunk).enumerate() {
                    let mut frame = Vec::with_capacity(HEADER + part.len());
                    frame.extend_from_slice(&sequence.to_be_bytes());
                    frame.push(index as u8);
                    frame.push(count);
                    frame.extend_from_slice(part);
                    // Dropping a datagram under congestion is safe. The inner
                    // QUIC connection handles retransmission and congestion.
                    if connection.send_datagram(Bytes::from(frame)).is_err() { break; }
                }
                uploaded += length as u64;
            }
            incoming = connection.read_datagram() => {
                let frame = incoming?;
                if let Some(packet) = pending.push(&frame, Instant::now())
                    && let Some(local) = local
                {
                    socket.send_to(&packet, local).await?;
                    downloaded += packet.len() as u64;
                }
            }
            _ = tick.tick() => {
                let paths = connection.paths();
                let selected = (&paths).into_iter().find(|p| p.is_selected());
                let (kind, rtt_ms) = selected.map_or(("connecting", None), |p| {
                    (if p.is_ip() { "direct" } else if p.is_relay() { "relay" } else { "connecting" }, Some(p.rtt().as_millis() as u64))
                });
                stats.send_replace(PathStats { kind: kind.into(), rtt_ms, upload_bytes_per_second: uploaded, download_bytes_per_second: downloaded });
                uploaded = 0;
                downloaded = 0;
                pending.expire(Instant::now());
            }
        }
    }
}

async fn dynamic_bridge(
    endpoint: Endpoint,
    addr: EndpointAddr,
    socket: Arc<UdpSocket>,
    source: SocketAddr,
    mut packets: mpsc::Receiver<Bytes>,
    stats: watch::Sender<PathStats>,
) -> Result<()> {
    let connection = tokio::time::timeout(Duration::from_secs(20), endpoint.connect(addr, ALPN))
        .await
        .map_err(|_| "The peer tunnel connection timed out")??;
    let mut pending = Assembler::default();
    let mut sequence = 0u64;
    let mut last_packet = tokio::time::Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let (mut uploaded, mut downloaded) = (0u64, 0u64);
    loop {
        tokio::select! {
            packet = packets.recv() => {
                let Some(packet) = packet else { break };
                last_packet = tokio::time::Instant::now();
                sequence = sequence.wrapping_add(1);
                send_packet(&connection, sequence, &packet)?;
                uploaded += packet.len() as u64;
            }
            incoming = connection.read_datagram() => {
                let frame = incoming?;
                last_packet = tokio::time::Instant::now();
                if let Some(packet) = pending.push(&frame, Instant::now()) {
                    socket.send_to(&packet, source).await?;
                    downloaded += packet.len() as u64;
                }
            }
            _ = tick.tick() => {
                if last_packet.elapsed() > Duration::from_secs(60) { break; }
                pending.expire(Instant::now());
                publish_stats(&connection, &stats, uploaded, downloaded);
                uploaded = 0;
                downloaded = 0;
            }
        }
    }
    connection.close(0u32.into(), b"Local controller disconnected");
    Ok(())
}

fn send_packet(connection: &Connection, sequence: u64, packet: &[u8]) -> Result<()> {
    let max = connection
        .max_datagram_size()
        .ok_or("Peer datagrams unavailable")?;
    let chunk = max
        .checked_sub(HEADER)
        .filter(|n| *n > 0)
        .ok_or("Peer datagrams too small")?;
    if packet.is_empty() || packet.len() > MAX_PACKET || packet.len().div_ceil(chunk) > MAX_PARTS {
        return Ok(());
    }
    let count = packet.len().div_ceil(chunk) as u8;
    for (index, part) in packet.chunks(chunk).enumerate() {
        let mut frame = Vec::with_capacity(HEADER + part.len());
        frame.extend_from_slice(&sequence.to_be_bytes());
        frame.push(index as u8);
        frame.push(count);
        frame.extend_from_slice(part);
        if connection.send_datagram(Bytes::from(frame)).is_err() {
            break;
        }
    }
    Ok(())
}

fn publish_stats(
    connection: &Connection,
    stats: &watch::Sender<PathStats>,
    uploaded: u64,
    downloaded: u64,
) {
    let paths = connection.paths();
    let selected = (&paths).into_iter().find(|p| p.is_selected());
    let (kind, rtt_ms) = selected.map_or(("connecting", None), |p| {
        (
            if p.is_ip() {
                "direct"
            } else if p.is_relay() {
                "relay"
            } else {
                "connecting"
            },
            Some(p.rtt().as_millis() as u64),
        )
    });
    stats.send_replace(PathStats {
        kind: kind.into(),
        rtt_ms,
        upload_bytes_per_second: uploaded,
        download_bytes_per_second: downloaded,
    });
}

struct Parts {
    created: Instant,
    count: usize,
    data: [Option<Vec<u8>>; MAX_PARTS],
}

#[derive(Default)]
struct Assembler(HashMap<u64, Parts>);

impl Assembler {
    fn expire(&mut self, now: Instant) {
        self.0.retain(|_, entry| {
            now.saturating_duration_since(entry.created) < Duration::from_secs(2)
        });
    }

    fn push(&mut self, frame: &[u8], now: Instant) -> Option<Vec<u8>> {
        if frame.len() <= HEADER || frame.len() > HEADER + MAX_PACKET {
            return None;
        }
        let seq = u64::from_be_bytes(frame[..8].try_into().ok()?);
        let index = usize::from(frame[8]);
        let count = usize::from(frame[9]);
        if count == 0 || count > MAX_PARTS || index >= count {
            return None;
        }
        if !self.0.contains_key(&seq) && self.0.len() >= MAX_PENDING {
            return None;
        }
        let entry = self.0.entry(seq).or_insert_with(|| Parts {
            created: now,
            count,
            data: Default::default(),
        });
        if entry.count != count || entry.data[index].is_some() {
            return None;
        }
        entry.data[index] = Some(frame[HEADER..].to_vec());
        if entry.data[..count].iter().any(Option::is_none) {
            return None;
        }
        let entry = self.0.remove(&seq)?;
        let packet: Vec<u8> = entry.data.into_iter().flatten().flatten().collect();
        (packet.len() <= MAX_PACKET).then_some(packet)
    }
}

#[cfg(all(test, feature = "relay-server-test"))]
mod relay_server_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn part(seq: u64, index: u8, count: u8, data: &[u8]) -> Vec<u8> {
        [seq.to_be_bytes().as_slice(), &[index, count], data].concat()
    }

    #[test]
    fn reassembles_out_of_order_and_bounds_pending() {
        let now = Instant::now();
        let mut assembler = Assembler::default();
        assert!(assembler.push(&part(1, 1, 2, b"world"), now).is_none());
        assert_eq!(
            assembler.push(&part(1, 0, 2, b"hello "), now),
            Some(b"hello world".to_vec())
        );
        for seq in 0..MAX_PENDING {
            assert!(assembler.push(&part(seq as u64, 0, 2, b"x"), now).is_none());
        }
        assert!(assembler.push(&part(999, 0, 2, b"x"), now).is_none());
        assert_eq!(assembler.0.len(), MAX_PENDING);
        assembler.expire(now + Duration::from_secs(3));
        assert!(assembler.0.is_empty());
        assert!(assembler.push(&part(2, 9, 2, b"x"), now).is_none());
    }

    #[test]
    fn rejects_insecure_relays_and_mismatched_tickets() {
        assert!(relay_url("http://example.com").is_err());
        assert!(relay_url("https://example.com").is_ok());
        for url in [
            "https://user:password@example.com",
            "https://example.com/?token=secret",
            "https://example.com/#secret",
        ] {
            assert!(validate_relay_url(url).is_err());
        }
        assert!(parse_ticket("bad", &relay_url("https://example.com").unwrap()).is_err());
    }

    #[test]
    fn routing_keys_are_stable_separate_and_never_replaced_on_corruption() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path();
        let first = route_key(path, 51821)?.public();
        assert_eq!(route_key(path, 51821)?.public(), first);
        assert_ne!(route_key(path, 51822)?.public(), first);

        let key_path = path.join("iroh-route-51821.key");
        fs::write(&key_path, b"invalid")?;
        assert!(route_key(path, 51821).is_err());
        assert_eq!(fs::read(key_path)?, b"invalid");
        Ok(())
    }

    #[test]
    fn tickets_must_match_the_selected_relay() -> Result<()> {
        let relay = relay_url("https://relay.example")?;
        let other = relay_url("https://other.example")?;
        let addr = EndpointAddr::new(SecretKey::generate().public()).with_relay_url(relay.clone());
        let ticket = ticket_for(addr)?;
        assert!(parse_ticket(&ticket, &relay).is_ok());
        assert!(parse_ticket(&ticket, &other).is_err());
        assert!(parse_ticket(&format!("{PREFIX}%%%"), &relay).is_err());
        assert!(parse_ticket(&"x".repeat(MAX_TICKET + 1), &relay).is_err());
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn saved_route_reaches_restarted_endpoint_and_pins_inner_identity() -> Result<()> {
        use relay_identity::DeviceIdentity;
        use relay_protocol::{Message, PeerInfo};
        use relay_transport::{AgentServer, ClientTransport, ConnectMode};

        async fn local_endpoint(key: SecretKey, addr: SocketAddr) -> Result<Endpoint> {
            Ok(Endpoint::builder(presets::Minimal)
                .clear_ip_transports()
                .bind_addr(addr)?
                .secret_key(key)
                .alpns(vec![ALPN.to_vec()])
                .bind()
                .await?)
        }

        fn info(id: &DeviceIdentity) -> PeerInfo {
            PeerInfo {
                device_id: id.device_id().into(),
                name: "test".into(),
                os: "test".into(),
                arch: "test".into(),
                agent_version: "test".into(),
                uptime_ms: 0,
            }
        }

        tokio::time::timeout(Duration::from_secs(20), async {
            let directory = tempfile::tempdir()?;
            let relay = relay_url("https://relay.example")?;
            let key = route_key(directory.path(), 51821)?;
            let original = local_endpoint(key, "127.0.0.1:0".parse()?).await?;
            let addr = original
                .bound_sockets()
                .into_iter()
                .find(SocketAddr::is_ipv4)
                .ok_or("Missing IPv4 socket")?;
            // Simulate a saved ticket, then stop and recreate the host.
            let ticket = ticket_for(
                EndpointAddr::new(original.id())
                    .with_relay_url(relay.clone())
                    .with_ip_addr(addr),
            )?;
            original.close().await;
            drop(original);

            let restarted = local_endpoint(route_key(directory.path(), 51821)?, addr).await?;
            let saved = parse_ticket(&ticket, &relay)?;
            assert_eq!(saved.id, restarted.id());
            let host = DeviceIdentity::generate()?;
            let controller = DeviceIdentity::generate()?;
            let server = AgentServer::bind(&host, "127.0.0.1:0".parse()?)?;
            let hosted = Hosted::serve(restarted, server.local_addr()?, ticket.clone());
            let client_endpoint = endpoint(None, None).await?;
            let connection = client_endpoint.connect(saved, ALPN).await?;
            let client = ClientTransport::new("127.0.0.1:0".parse()?)?;
            let tunnel =
                Tunnel::from_connection(client_endpoint, connection, Some(client.local_addr()?))
                    .await?;

            let (controller_result, host_result) = tokio::join!(
                async {
                    let mut session = client
                        .connect(
                            &controller,
                            tunnel.address(),
                            ConnectMode::Pinned {
                                cert_der: host.cert_der(),
                            },
                        )
                        .await?;
                    session.handshake(info(&controller)).await?;
                    session.send(&Message::Heartbeat { sent_ms: 7 }).await?;
                    assert!(matches!(
                        session.recv().await?,
                        Message::HeartbeatAck { sent_ms: 7, .. }
                    ));
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                },
                async {
                    let mut session = server.accept().await?;
                    assert_eq!(session.peer_device_id(), controller.device_id());
                    session.handshake(info(&host)).await?;
                    assert!(matches!(
                        session.recv().await?,
                        Message::Heartbeat { sent_ms: 7 }
                    ));
                    session
                        .send(&Message::HeartbeatAck {
                            sent_ms: 7,
                            uptime_ms: 0,
                        })
                        .await?;
                    session.connection().closed().await;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                }
            );
            controller_result?;
            host_result?;
            drop((tunnel, hosted));
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await??;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn encrypted_relay_transport_crosses_the_tunnel() -> Result<()> {
        use relay_identity::DeviceIdentity;
        use relay_protocol::{Message, PeerInfo};
        use relay_transport::{AgentServer, ClientTransport, ConnectMode};

        fn info(id: &DeviceIdentity) -> PeerInfo {
            PeerInfo {
                device_id: id.device_id().into(),
                name: "test".into(),
                os: "test".into(),
                arch: "test".into(),
                agent_version: "test".into(),
                uptime_ms: 0,
            }
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            let host_id = DeviceIdentity::generate()?;
            let client_id = DeviceIdentity::generate()?;
            let server = AgentServer::bind(&host_id, "127.0.0.1:0".parse()?)?;
            let host_endpoint = endpoint(None, None).await?;
            let port = host_endpoint
                .bound_sockets()
                .into_iter()
                .find(|addr| addr.is_ipv4())
                .ok_or("Missing IPv4 socket")?
                .port();
            let addr = EndpointAddr::new(host_endpoint.id())
                .with_ip_addr(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
            let hosted = Hosted::serve(
                host_endpoint,
                server.local_addr()?,
                ticket_for(addr.clone())?,
            );
            let client_endpoint = endpoint(None, None).await?;
            let connection = client_endpoint.connect(addr, ALPN).await?;
            let client = ClientTransport::new("127.0.0.1:0".parse()?)?;
            let tunnel =
                Tunnel::from_connection(client_endpoint, connection, Some(client.local_addr()?))
                    .await?;
            let (controller, agent) = tokio::join!(
                async {
                    let mut session = client
                        .connect(
                            &client_id,
                            tunnel.address(),
                            ConnectMode::Pinned {
                                cert_der: host_id.cert_der(),
                            },
                        )
                        .await?;
                    session.handshake(info(&client_id)).await?;
                    session.send(&Message::Heartbeat { sent_ms: 42 }).await?;
                    assert!(matches!(
                        session.recv().await?,
                        Message::HeartbeatAck { sent_ms: 42, .. }
                    ));
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                },
                async {
                    let mut session = server.accept().await?;
                    assert_eq!(session.peer_device_id(), client_id.device_id());
                    session.handshake(info(&host_id)).await?;
                    assert!(matches!(
                        session.recv().await?,
                        Message::Heartbeat { sent_ms: 42 }
                    ));
                    session
                        .send(&Message::HeartbeatAck {
                            sent_ms: 42,
                            uptime_ms: 0,
                        })
                        .await?;
                    session.connection().closed().await;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                }
            );
            controller?;
            agent?;
            drop(tunnel);
            drop(hosted);
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await??;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dynamic_proxy_keeps_concurrent_local_connections_separate() -> Result<()> {
        use relay_identity::DeviceIdentity;
        use relay_protocol::PeerInfo;
        use relay_transport::{AgentServer, ClientTransport, ConnectMode};

        fn info(id: &DeviceIdentity) -> PeerInfo {
            PeerInfo {
                device_id: id.device_id().into(),
                name: "test".into(),
                os: "test".into(),
                arch: "test".into(),
                agent_version: "test".into(),
                uptime_ms: 0,
            }
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            let host_id = DeviceIdentity::generate()?;
            let controller = DeviceIdentity::generate()?;
            let server = AgentServer::bind(&host_id, "127.0.0.1:0".parse()?)?;
            let host_endpoint = endpoint(None, None).await?;
            let port = host_endpoint
                .bound_sockets()
                .into_iter()
                .find(|addr| addr.is_ipv4())
                .ok_or("Missing IPv4 socket")?
                .port();
            let addr = EndpointAddr::new(host_endpoint.id())
                .with_ip_addr(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
            let hosted = Hosted::serve(
                host_endpoint,
                server.local_addr()?,
                ticket_for(addr.clone())?,
            );
            let tunnel = Tunnel::serve_dynamic(endpoint(None, None).await?, addr).await?;
            let first = ClientTransport::new("127.0.0.1:0".parse()?)?;
            let second = ClientTransport::new("127.0.0.1:0".parse()?)?;
            let controller_ref = &controller;
            let host_ref = &host_id;
            let proxy = tunnel.address();
            let dial = |client: ClientTransport| async move {
                let mut session = client
                    .connect(
                        controller_ref,
                        proxy,
                        ConnectMode::Pinned {
                            cert_der: host_ref.cert_der(),
                        },
                    )
                    .await?;
                session.handshake(info(controller_ref)).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>((client, session))
            };
            let accept = async {
                let mut sessions = Vec::new();
                for _ in 0..2 {
                    let mut session = server.accept().await?;
                    session.handshake(info(&host_id)).await?;
                    sessions.push(session);
                }
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(sessions)
            };
            let (a, b, hosts) = tokio::join!(dial(first), dial(second), accept);
            let a = a?;
            let b = b?;
            let hosts = hosts?;
            assert_eq!(a.1.peer_device_id(), host_id.device_id());
            assert_eq!(b.1.peer_device_id(), host_id.device_id());
            assert_eq!(hosts.len(), 2);
            drop((a, b, hosts, tunnel, hosted));
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await??;
        Ok(())
    }
}
