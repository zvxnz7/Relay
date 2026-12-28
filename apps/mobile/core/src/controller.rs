//! Pairing, pinned connections and management requests. No private keys are written to disk.
use relay_connectivity::{InternetConfig, Tunnel};
use relay_identity::{DeviceIdentity, cert_der_from_pem, cert_pem_from_der};
use relay_pairing::{TrustStore, TrustedDevice, invitation::Invitation};
use relay_protocol::{Message, PROTOCOL_VERSION, PeerInfo, management};
use relay_transport::{ClientTransport, ConnectMode, RelayConnection};
use serde::Deserialize;
use std::{net::SocketAddr, path::PathBuf, sync::Mutex, time::Duration};

use crate::wire::Result;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Route {
    pub address: Option<SocketAddr>,
    pub internet: Option<InternetConfig>,
}

pub struct LiveConnection {
    inner: RelayConnection,
    _client: ClientTransport,
}
impl std::ops::Deref for LiveConnection {
    type Target = RelayConnection;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl std::ops::DerefMut for LiveConnection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}
impl LiveConnection {
    pub fn into_streams(
        self,
    ) -> (
        quinn::Connection,
        quinn::SendStream,
        quinn::RecvStream,
        ClientTransport,
    ) {
        let (connection, tx, rx) = self.inner.into_streams();
        (connection, tx, rx, self._client)
    }
}

struct Pending {
    connection: LiveConnection,
    _tunnel: Option<Tunnel>,
    peer: PeerInfo,
    route: Route,
    request_id: String,
    created: std::time::Instant,
}

pub struct Controller {
    pub identity: DeviceIdentity,
    pub trust: TrustStore,
    pending: Mutex<Option<Pending>>,
}

impl Controller {
    pub fn new(key: &str, cert: &str, directory: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            identity: DeviceIdentity::from_pem(key, cert)?,
            trust: TrustStore::open(TrustStore::in_directory(&directory))?,
            pending: Mutex::new(None),
        })
    }

    fn info(&self) -> PeerInfo {
        PeerInfo {
            device_id: self.identity.device_id().into(),
            name: "Relay Mobile".into(),
            os: if cfg!(target_os = "android") {
                "android"
            } else if cfg!(target_os = "ios") {
                "ios"
            } else {
                "mobile"
            }
            .into(),
            arch: std::env::consts::ARCH.into(),
            agent_version: env!("CARGO_PKG_VERSION").into(),
            uptime_ms: 0,
        }
    }

    async fn connect(&self, address: SocketAddr, mode: ConnectMode<'_>) -> Result<LiveConnection> {
        if address.port() == 0 || address.ip().is_unspecified() {
            return Err("Enter a reachable address and port".into());
        }
        let bind = if address.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()?;
        let client = ClientTransport::new(bind)?;
        let inner = tokio::time::timeout(
            Duration::from_secs(8),
            client.connect(&self.identity, address, mode),
        )
        .await??;
        Ok(LiveConnection {
            inner,
            _client: client,
        })
    }

    async fn routed(
        &self,
        route: &Route,
        mode: ConnectMode<'_>,
    ) -> Result<(LiveConnection, Option<Tunnel>)> {
        if let Some(address) = route.address {
            match self.connect(address, mode).await {
                Ok(connection) => return Ok((connection, None)),
                Err(error) if route.internet.is_none() => return Err(error),
                Err(_) => {}
            }
        }
        let config = route
            .internet
            .as_ref()
            .ok_or("An address or internet ticket is required")?;
        let tunnel = Tunnel::connect_dynamic(config).await?;
        let connection = self.connect(tunnel.address(), mode).await?;
        Ok((connection, Some(tunnel)))
    }

    async fn hello(&self, connection: &mut RelayConnection) -> Result<PeerInfo> {
        Ok(
            tokio::time::timeout(Duration::from_secs(8), connection.handshake(self.info()))
                .await??,
        )
    }

    fn save(&self, connection: &RelayConnection, peer: &PeerInfo, route: &Route) -> Result<()> {
        self.trust.add(TrustedDevice {
            device_id: peer.device_id.clone(),
            name: peer.name.clone(),
            os: peer.os.clone(),
            tls_cert_pem: cert_pem_from_der(connection.peer_cert_der()),
            endpoint_hint: route.address.map(|v| v.to_string()),
            manual_endpoint: route.address.is_some(),
            paired_at_ms: relay_pairing::current_time_ms(),
            protocol_version: PROTOCOL_VERSION,
        })?;
        Ok(())
    }

    /// The invitation fingerprint is checked before its one-time secret is sent.
    pub async fn pair_invitation(&self, value: &str, route: Route) -> Result<String> {
        let invitation = Invitation::parse(value)?;
        let id = invitation.host_id().to_owned();
        if id == self.identity.device_id() || self.trust.contains(&id) {
            return Err("Device is already trusted or local".into());
        }
        let (mut connection, _tunnel) = self.routed(&route, ConnectMode::Pairing).await?;
        if connection.peer_device_id() != id {
            connection.close("Fingerprint mismatch");
            return Err("Invitation fingerprint does not match the host".into());
        }
        let peer = self.hello(&mut connection).await?;
        let request_id = format!("{:016x}", rand::random::<u64>());
        connection
            .send(&Message::PairingInvitation {
                request_id: request_id.clone(),
                token: invitation.token(),
            })
            .await?;
        match tokio::time::timeout(Duration::from_secs(15), connection.recv()).await?? {
            Message::PairingApproved {
                request_id: reply,
                device_id,
            } if reply == request_id && device_id == id => {}
            Message::PairingRejected { reason, .. } => return Err(reason.into()),
            _ => return Err("Unexpected pairing response".into()),
        }
        self.save(&connection, &peer, &route)?;
        connection.close("Pairing complete");
        Ok(id)
    }

    /// Starts comparison-code pairing. Confirmation is a separate explicit action.
    pub async fn pair_start(&self, route: Route) -> Result<(String, String)> {
        let (mut connection, tunnel) = self.routed(&route, ConnectMode::Pairing).await?;
        let peer = self.hello(&mut connection).await?;
        if peer.device_id == self.identity.device_id() || self.trust.contains(&peer.device_id) {
            return Err("Device is already trusted or local".into());
        }
        let request_id = format!("{:016x}", rand::random::<u64>());
        let mut nonce = [0; 32];
        rand::fill(&mut nonce);
        connection
            .send(&Message::PairingRequest {
                request_id: request_id.clone(),
                nonce,
                peer: self.info(),
            })
            .await?;
        match tokio::time::timeout(Duration::from_secs(15), connection.recv()).await?? {
            Message::PairingOffer {
                request_id: reply, ..
            } if reply == request_id => {}
            Message::PairingRejected { reason, .. } => return Err(reason.into()),
            _ => return Err("Unexpected pairing offer".into()),
        }
        let code = relay_pairing::derive_sas(
            self.identity.device_id(),
            &peer.device_id,
            &connection.channel_binding()?,
            PROTOCOL_VERSION,
        );
        let id = peer.device_id.clone();
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| "Pairing state unavailable")?;
        if let Some(old) = pending.take() {
            old.connection.close("Pairing replaced");
        }
        *pending = Some(Pending {
            connection,
            _tunnel: tunnel,
            peer,
            route,
            request_id,
            created: std::time::Instant::now(),
        });
        Ok((id, code))
    }

    pub async fn pair_confirm(&self) -> Result<String> {
        let pending = self
            .pending
            .lock()
            .map_err(|_| "Pairing state unavailable")?
            .take()
            .ok_or("No pending pairing")?;
        if pending.created.elapsed() > Duration::from_secs(90) {
            return Err("Pairing expired".into());
        }
        let mut connection = pending.connection;
        connection
            .send(&Message::PairingConfirm {
                request_id: pending.request_id.clone(),
            })
            .await?;
        match tokio::time::timeout(Duration::from_secs(90), connection.recv()).await?? {
            Message::PairingApproved {
                request_id,
                device_id,
            } if request_id == pending.request_id && device_id == pending.peer.device_id => {}
            Message::PairingRejected { reason, .. } => return Err(reason.into()),
            _ => return Err("Unexpected pairing approval".into()),
        }
        self.save(&connection, &pending.peer, &pending.route)?;
        connection.close("Pairing complete");
        Ok(pending.peer.device_id)
    }

    pub fn pair_cancel(&self) -> Result<()> {
        if let Some(pending) = self
            .pending
            .lock()
            .map_err(|_| "Pairing state unavailable")?
            .take()
        {
            pending.connection.close("Pairing cancelled");
        }
        Ok(())
    }

    /// Recheck both the current authorization and the certificate pinned for this connection.
    pub(crate) fn verify_trust(&self, id: &str, cert_der: &[u8]) -> Result<()> {
        self.trust.refresh()?;
        let device = self.trust.get(id).ok_or("Device trust was revoked")?;
        if cert_der_from_pem(&device.tls_cert_pem)? != cert_der {
            return Err("Device certificate changed; pair again".into());
        }
        Ok(())
    }

    /// Establishes a connection only after refreshing the local trust store and pinning the certificate.
    pub async fn trusted(
        &self,
        id: &str,
        route: Option<Route>,
    ) -> Result<(LiveConnection, Option<Tunnel>)> {
        self.trust.refresh()?;
        let device = self.trust.get(id).ok_or("Device is not trusted")?;
        let route = route.unwrap_or(Route {
            address: device
                .endpoint_hint
                .as_deref()
                .map(str::parse)
                .transpose()?,
            internet: None,
        });
        let der = cert_der_from_pem(&device.tls_cert_pem)?;
        let (mut connection, tunnel) = self
            .routed(&route, ConnectMode::Pinned { cert_der: &der })
            .await?;
        if connection.peer_device_id() != id {
            connection.close("Fingerprint mismatch");
            return Err("Pinned identity mismatch".into());
        }
        self.hello(&mut connection).await?;
        // A revocation or pin change may occur while the network handshake is in flight.
        if let Err(error) = self.verify_trust(id, &der) {
            connection.close("Device trust changed");
            return Err(error);
        }
        Ok((connection, tunnel))
    }

    pub async fn manage(
        &self,
        id: &str,
        route: Option<Route>,
        request: management::Request,
    ) -> Result<management::Response> {
        if matches!(
            request,
            management::Request::Terminal
                | management::Request::InteractiveTerminal { .. }
                | management::Request::ContainerTerminal { .. }
        ) {
            return Err("Terminal requests need a terminal session".into());
        }
        let (mut connection, _tunnel) = self.trusted(id, route).await?;
        connection
            .send(&Message::ManagementRequest { request })
            .await?;
        let result = tokio::time::timeout(Duration::from_secs(15), connection.recv()).await??;
        connection.close("Management complete");
        match result {
            Message::ManagementResponse { response } => Ok(response),
            Message::Error { message, .. } => Err(message.into()),
            _ => Err("Unexpected management response".into()),
        }
    }
}
