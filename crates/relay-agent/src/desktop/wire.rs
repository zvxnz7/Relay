use super::*;
use bincode::Options;
use relay_transport::{AgentServer, ClientTransport, ConnectMode};
use serde::de::DeserializeOwned;

#[derive(Debug, thiserror::Error)]
#[error("Host fingerprint mismatch")]
pub(super) struct PeerMismatch;

pub type Pair = (quinn::SendStream, quinn::RecvStream);
pub struct Channels {
    pub connection: quinn::Connection,
    pub control: Pair,
    pub video: Pair,
    pub clipboard: Pair,
    pub files: Pair,
    pub audio: Pair,
    pub library: Pair,
    pub receipts: Pair,
    // Retain the socket for the entire authenticated session.
    _server: Option<AgentServer>,
    _client: Option<ClientTransport>,
}
pub async fn send<T: Serialize>(s: &mut quinn::SendStream, v: &T, limit: u64) -> Result<()> {
    let b = bincode::options().with_limit(limit).serialize(v)?;
    s.write_all(&(b.len() as u32).to_be_bytes()).await?;
    s.write_all(&b).await?;
    Ok(())
}
pub async fn recv<T: DeserializeOwned>(r: &mut quinn::RecvStream, limit: u64) -> Result<T> {
    let mut prefix = [0; 4];
    r.read_exact(&mut prefix).await?;
    let n = u32::from_be_bytes(prefix);
    if u64::from(n) > limit {
        return Err("Oversized session message".into());
    }
    let mut bytes = vec![0; n as usize];
    r.read_exact(&mut bytes).await?;
    Ok(bincode::options().with_limit(limit).deserialize(&bytes)?)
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
pub async fn connect(
    id: &DeviceIdentity,
    peer: &str,
    addr: SocketAddr,
    host: bool,
    pinned_cert: Option<&[u8]>,
    ready: impl FnOnce(SocketAddr),
) -> Result<Channels> {
    let mut server = None;
    let mut client = None;
    let hello = crate::info::peer_info(
        id,
        &crate::info::SystemInfo::collect(),
        "Relay desktop",
        Instant::now(),
    );
    let (connection, tx, rx) = if host {
        let endpoint = AgentServer::bind(id, addr)?;
        ready(endpoint.local_addr()?);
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
            session.handshake(hello).await?;
            server = Some(endpoint);
            break session.into_streams();
        }
    } else {
        let endpoint = ClientTransport::new(
            if addr.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            }
            .parse()?,
        )?;
        let mode = pinned_cert.map_or(ConnectMode::Pairing, |cert_der| ConnectMode::Pinned {
            cert_der,
        });
        let mut session = endpoint.connect(id, addr, mode).await?;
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
    Ok(Channels {
        connection,
        control: (tx, rx),
        video,
        clipboard,
        files,
        audio,
        library,
        receipts,
        _server: server,
        _client: client,
    })
}
