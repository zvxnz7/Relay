use super::*;
use bincode::Options;
use relay_connectivity::{Hosted, InternetConfig, PathStats, Tunnel};
use relay_transport::{AgentServer, ClientTransport, ConnectMode};
use serde::de::DeserializeOwned;

#[derive(Debug, thiserror::Error)]
#[error("Host fingerprint mismatch")]
pub(super) struct PeerMismatch;

pub type Pair = (quinn::SendStream, quinn::RecvStream);
pub enum Network {
    Hosted(Arc<Hosted>),
    Tunnel(Tunnel),
}
impl Network {
    pub fn stats(&self) -> PathStats {
        match self {
            Self::Hosted(hosted) => hosted.stats(),
            Self::Tunnel(tunnel) => tunnel.stats(),
        }
    }
}
pub struct Channels {
    pub connection: quinn::Connection,
    pub control: Pair,
    pub video: Pair,
    pub clipboard: Pair,
    pub files: Pair,
    pub audio: Pair,
    pub microphone: Pair,
    pub library: Pair,
    pub receipts: Pair,
    pub network: Option<Network>,
    // Retain the socket for the entire authenticated session.
    pub server: Option<Arc<AgentServer>>,
    _client: Option<ClientTransport>,
}
pub async fn send<T: Serialize>(s: &mut quinn::SendStream, v: &T, limit: u64) -> Result<()> {
    let b = bincode::options().with_limit(limit).serialize(v)?;
    s.write_all(&(b.len() as u32).to_be_bytes()).await?;
    s.write_all(&b).await?;
    Ok(())
}
pub async fn recv<T: DeserializeOwned>(r: &mut quinn::RecvStream, limit: u64) -> Result<T> {
    Ok(bincode::options()
        .with_limit(limit)
        .deserialize(&recv_bytes(r, limit).await?)?)
}

pub async fn recv_bytes(r: &mut quinn::RecvStream, limit: u64) -> Result<Vec<u8>> {
    let mut prefix = [0; 4];
    r.read_exact(&mut prefix).await?;
    let n = u32::from_be_bytes(prefix);
    if u64::from(n) > limit {
        return Err("Oversized session message".into());
    }
    let mut bytes = vec![0; n as usize];
    r.read_exact(&mut bytes).await?;
    Ok(bytes)
}
async fn channel(c: &quinn::Connection, host: bool, tag: u8) -> Result<Pair> {
    let (mut tx, mut rx) = if host {
        c.accept_bi().await?
    } else {
        c.open_bi().await?
    };
    if host {
        if recv::<u8>(&mut rx, 8).await? != tag {
            return Err("Unexpected channel".into());
        }
    } else {
        send(&mut tx, &tag, 8).await?;
    }
    tx.set_priority(match tag {
        1 => 2,
        2 => 1,
        _ => 0,
    })?;
    Ok((tx, rx))
}
#[cfg(test)]
pub async fn connect(
    id: &DeviceIdentity,
    peer: &str,
    addr: SocketAddr,
    host: bool,
    pinned_cert: Option<&[u8]>,
    ready: impl FnOnce(SocketAddr),
) -> Result<Channels> {
    connect_with_internet(
        id,
        peer,
        addr,
        host,
        pinned_cert,
        None,
        None,
        None,
        None,
        |addr, _| ready(addr),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn connect_with_internet(
    id: &DeviceIdentity,
    peer: &str,
    addr: SocketAddr,
    host: bool,
    pinned_cert: Option<&[u8]>,
    internet: Option<&InternetConfig>,
    directory: Option<&std::path::Path>,
    previous_host: Option<Arc<Hosted>>,
    previous_server: Option<Arc<AgentServer>>,
    ready: impl FnOnce(SocketAddr, Option<String>),
) -> Result<Channels> {
    let mut server = None;
    let mut client = None;
    let mut network = None;
    let hello = crate::info::peer_info(
        id,
        &crate::info::SystemInfo::collect(),
        "Relay desktop",
        Instant::now(),
    );
    let (connection, tx, rx) = if host {
        let endpoint = match previous_server {
            Some(endpoint) => endpoint,
            None => Arc::new(AgentServer::bind(id, addr)?),
        };
        let bound = endpoint.local_addr()?;
        let ticket = if let Some(config) = internet {
            if !bound.is_ipv4() || !(bound.ip().is_unspecified() || bound.ip().is_loopback()) {
                return Err(
                    "Internet hosting requires a wildcard or loopback IPv4 listen address".into(),
                );
            }
            let local = SocketAddr::from(([127, 0, 0, 1], bound.port()));
            let hosted = match previous_host {
                Some(hosted) => hosted,
                None => Arc::new(
                    Hosted::start(
                        &config.relay_url,
                        config.relay_token.as_deref(),
                        local,
                        directory,
                    )
                    .await?,
                ),
            };
            let ticket = hosted.ticket().to_owned();
            network = Some(Network::Hosted(hosted));
            Some(ticket)
        } else {
            None
        };
        ready(bound, ticket);
        loop {
            let mut session =
                match tokio::time::timeout(Duration::from_secs(5), endpoint.accept()).await {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        tracing::warn!(%e,"Rejected incoming connection");
                        continue;
                    }
                    Err(_) => continue,
                };
            if session.peer_device_id() != peer
                || pinned_cert.is_some_and(|cert| cert != session.peer_cert_der())
            {
                session.close("Not authorized");
                continue;
            }
            if let Err(error) = session.handshake(hello.clone()).await {
                tracing::warn!(%error, "Rejected desktop handshake");
                continue;
            }
            server = Some(endpoint);
            break session.into_streams();
        }
    } else {
        let mode = pinned_cert.map_or(ConnectMode::Pairing, |cert_der| ConnectMode::Pinned {
            cert_der,
        });
        let direct = if !addr.ip().is_unspecified() {
            let endpoint = ClientTransport::new(
                if addr.is_ipv4() {
                    "0.0.0.0:0"
                } else {
                    "[::]:0"
                }
                .parse()?,
            )?;
            let attempt = endpoint.connect(id, addr, mode);
            let result = if internet.is_some() {
                tokio::time::timeout(Duration::from_secs(2), attempt)
                    .await
                    .ok()
                    .and_then(|result| result.ok())
            } else {
                Some(attempt.await?)
            };
            result.map(|session| (endpoint, session))
        } else {
            None
        };
        let (endpoint, mut session) = match direct {
            Some(direct) => direct,
            None => {
                let config = internet.ok_or("A reachable host address is required")?;
                let endpoint = ClientTransport::new("127.0.0.1:0".parse()?)?;
                let tunnel = Tunnel::connect(config, endpoint.local_addr()?).await?;
                let session = endpoint.connect(id, tunnel.address(), mode).await?;
                network = Some(Network::Tunnel(tunnel));
                (endpoint, session)
            }
        };
        // Both full public-key fingerprints were exchanged out of band.
        // Never send even Hello until TLS proof of the expected key is checked.
        if session.peer_device_id() != peer {
            session.close("Wrong host");
            return Err(PeerMismatch.into());
        }
        session.handshake(hello).await?;
        client = Some(endpoint);
        session.into_streams()
    };
    tx.set_priority(3)?;
    let video = channel(&connection, host, 1).await?;
    let clipboard = channel(&connection, host, 2).await?;
    let files = channel(&connection, host, 3).await?;
    let audio = channel(&connection, host, 4).await?;
    let library = channel(&connection, host, 5).await?;
    let receipts = channel(&connection, host, 6).await?;
    let microphone = channel(&connection, host, 7).await?;
    Ok(Channels {
        connection,
        control: (tx, rx),
        video,
        clipboard,
        files,
        audio,
        microphone,
        library,
        receipts,
        network,
        server,
        _client: client,
    })
}
