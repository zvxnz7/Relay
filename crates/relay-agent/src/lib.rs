//! relay-agent — the agent runtime.
//!
//! Owns the persistent device identity, the trust store and the pending
//! pairing registry, binds the QUIC agent endpoint, advertises the device
//! over mDNS and serves controller connections:
//!
//! - **Trusted controller**: answers heartbeats and device-info requests.
//! - **Untrusted controller**: runs the SAS pairing flow — submits a pending
//!   request, waits for the local approval CLI and the controller's
//!   confirmation, then pins the controller into the trust store.
//!
//! Approval is deliberately out of band: `relay-agent pair approve <id>`
//! edits the pending-pairing JSON file and the running agent polls for the
//! change, so a headless machine can be paired from its own console.

mod admission;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod info;
pub mod management;
pub mod monitoring;
mod power_schedule;
mod processes;
mod terminal;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;
use tokio::task::JoinHandle;

use relay_discovery::{AdvertisedInfo, DiscoveryService};
use relay_identity::{
    DataRole, DeviceIdentity, cert_der_from_pem, cert_pem_from_der, default_data_dir,
};
use relay_pairing::{
    PairingRegistry, PairingRegistryConfig, PairingStatus, PendingPairingRequest, TrustStore,
    TrustedDevice, current_time_ms, derive_sas,
};
use relay_protocol::{Message, PROTOCOL_VERSION};
use relay_transport::{AgentServer, AgentSession, TransportError};

use crate::info::{SystemInfo, peer_info};

/// Default UDP/TLS port agents bind on.
pub const DEFAULT_PORT: u16 = 51820;

/// How often the agent re-checks the pending-pairing file for CLI decisions.
const PAIRING_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// How often the agent sweeps expired pairing requests.
const SWEEP_INTERVAL: Duration = Duration::from_secs(30);

/// Errors that can occur while starting or running an agent.
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// The persistent identity could not be loaded or created.
    #[error("identity: {0}")]
    Identity(#[from] relay_identity::IdentityError),
    /// The trust store could not be opened or written.
    #[error("trust store: {0}")]
    TrustStore(#[from] relay_pairing::TrustStoreError),
    /// The pending-pairing registry could not be opened or written.
    #[error("pairing registry: {0}")]
    Pairing(#[from] relay_pairing::PairingError),
    /// The QUIC/TLS endpoint failed.
    #[error("transport: {0}")]
    Transport(#[from] relay_transport::TransportError),
    /// mDNS advertising failed.
    #[error("discovery: {0}")]
    Discovery(#[from] relay_discovery::DiscoveryError),
    /// Filesystem or IO failure.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Configuration for [`AgentRuntime::start`].
#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// Directory holding the identity, trust store and pairing registry.
    pub data_dir: PathBuf,
    /// Address the agent endpoint binds.
    pub bind_addr: SocketAddr,
    /// Human-readable device name; defaults to the real hostname.
    pub display_name: Option<String>,
    /// Pairing registry limits (code TTL, rate limits).
    pub pairing: PairingRegistryConfig,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            data_dir: default_data_dir(DataRole::Agent),
            bind_addr: SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT)),
            display_name: None,
            pairing: PairingRegistryConfig::default(),
        }
    }
}

/// State shared between the agent's background tasks.
#[derive(Clone)]
struct SessionContext {
    identity: Arc<DeviceIdentity>,
    system: Arc<SystemInfo>,
    trust: Arc<TrustStore>,
    registry: Arc<PairingRegistry>,
    paired: tokio::sync::broadcast::Sender<(String, String)>,
    display_name: String,
    started: Instant,
    shutdown: watch::Receiver<bool>,
    data_dir: PathBuf,
    terminal_permits: Arc<tokio::sync::Semaphore>,
    monitor: monitoring::Monitor,
    power_schedule: power_schedule::PowerScheduler,
    restricted_service: bool,
}

impl SessionContext {
    /// The agent's [`PeerInfo`] as announced during handshake.
    fn peer_info(&self) -> relay_protocol::PeerInfo {
        peer_info(
            &self.identity,
            &self.system,
            &self.display_name,
            self.started,
        )
    }
}

/// A running agent: endpoint bound, device advertised, sessions served.
pub struct AgentRuntime {
    identity: Arc<DeviceIdentity>,
    system: Arc<SystemInfo>,
    trust: Arc<TrustStore>,
    registry: Arc<PairingRegistry>,
    paired: tokio::sync::broadcast::Sender<(String, String)>,
    /// Dropped on shutdown; sends the mDNS goodbye packet.
    _advertiser: Option<DiscoveryService>,
    discovery_error: Option<String>,
    local_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl AgentRuntime {
    /// Loads or creates the identity, binds the endpoint, starts advertising
    /// and spawns the session and pairing-sweep tasks.
    ///
    /// # Errors
    ///
    /// Propagates identity, trust store, registry, transport and discovery
    /// failures.
    pub async fn start(config: AgentConfig) -> Result<Self, AgentError> {
        Self::start_with_policy(config, false).await
    }

    /// Start a non-interactive service that exposes read-only system monitoring.
    /// Desktop input, shells, power actions and service control remain disabled
    /// even if a local grant would otherwise allow them.
    pub async fn start_restricted(config: AgentConfig) -> Result<Self, AgentError> {
        Self::start_with_policy(config, true).await
    }

    async fn start_with_policy(
        config: AgentConfig,
        restricted_service: bool,
    ) -> Result<Self, AgentError> {
        let identity = Arc::new(DeviceIdentity::load_or_create(&config.data_dir)?);
        let trust = Arc::new(TrustStore::open(TrustStore::in_directory(
            &config.data_dir,
        ))?);
        let registry = Arc::new(PairingRegistry::open(&config.data_dir, config.pairing)?);

        let system = Arc::new(SystemInfo::collect());
        let display_name = config
            .display_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| system.hostname.clone());

        let server = AgentServer::bind(&identity, config.bind_addr)?;
        let local_addr = server.local_addr()?;

        let advertised = AdvertisedInfo {
            device_id: identity.device_id().to_owned(),
            name: display_name.clone(),
            os: system.os.clone(),
            arch: system.arch.clone(),
            protocol_version: PROTOCOL_VERSION,
            agent_version: system.agent_version.clone(),
        };
        // A loopback-only listener cannot be reached by other machines. Avoid
        // advertising it on the LAN, including during local integration tests.
        let (advertiser, discovery_error) = if local_addr.ip().is_loopback() {
            (None, None)
        } else {
            let result = if local_addr.ip().is_unspecified() {
                DiscoveryService::advertise(&advertised, local_addr.port())
            } else {
                DiscoveryService::advertise_on(&advertised, local_addr)
            };
            match result {
                Ok(service) => (Some(service), None),
                Err(error) => (None, Some(error.to_string())),
            }
        };

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (paired, _) = tokio::sync::broadcast::channel(64);
        let context = SessionContext {
            paired: paired.clone(),
            identity: Arc::clone(&identity),
            system: Arc::clone(&system),
            trust: Arc::clone(&trust),
            registry: Arc::clone(&registry),
            display_name,
            started: Instant::now(),
            shutdown: shutdown_rx,
            data_dir: config.data_dir,
            terminal_permits: Arc::new(tokio::sync::Semaphore::new(8)),
            monitor: monitoring::Monitor::default(),
            power_schedule: power_schedule::PowerScheduler::default(),
            restricted_service,
        };

        let tasks = vec![
            tokio::spawn(accept_loop(server, context.clone())),
            tokio::spawn(sweep_loop(Arc::clone(&registry), context.shutdown.clone())),
        ];

        tracing::info!(
            device_id = %identity.device_id(),
            addr = %local_addr,
            "relay agent started"
        );

        Ok(Self {
            identity,
            system,
            trust,
            registry,
            paired,
            _advertiser: advertiser,
            discovery_error,
            local_addr,
            shutdown_tx,
            tasks,
        })
    }

    /// The agent's persistent identity.
    #[must_use]
    pub fn identity(&self) -> &DeviceIdentity {
        &self.identity
    }

    /// The agent's stable device identifier.
    #[must_use]
    pub fn device_id(&self) -> &str {
        self.identity.device_id()
    }

    /// The address the agent endpoint is bound to.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Whether the agent's core tasks are still running.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.tasks.iter().all(|task| !task.is_finished())
    }

    /// Wait until a core task exits unexpectedly.
    pub async fn wait_for_failure(&self) {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        loop {
            interval.tick().await;
            if !self.is_running() {
                return;
            }
        }
    }

    /// Direct connections remain available if mDNS advertising fails.
    pub fn discovery_error(&self) -> Option<&str> {
        self.discovery_error.as_deref()
    }

    /// The agent's trust store (shared with the approval CLI via disk).
    #[must_use]
    pub fn trust_store(&self) -> &TrustStore {
        &self.trust
    }

    /// Successful SAS pairings on this runtime, keyed by local request and peer.
    pub fn subscribe_pairings(&self) -> tokio::sync::broadcast::Receiver<(String, String)> {
        self.paired.subscribe()
    }

    /// The pending-pairing registry.
    #[must_use]
    pub fn pairing_registry(&self) -> &PairingRegistry {
        &self.registry
    }

    /// The agent machine's real system information.
    #[must_use]
    pub fn system_info(&self) -> &SystemInfo {
        &self.system
    }

    /// Signals shutdown and waits for the background tasks to finish.
    pub async fn shutdown(mut self) {
        let _ = self.shutdown_tx.send(true);
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
        tracing::info!("relay agent stopped");
    }
}

/// Accepts controller connections until shutdown.
async fn accept_loop(server: AgentServer, context: SessionContext) {
    let mut shutdown = context.shutdown.clone();
    let permits = Arc::new(tokio::sync::Semaphore::new(64));
    let mut admission = admission::Admission::new(Instant::now());
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = server.incoming() => match result {
                Ok(incoming) => {
                    if !admission.allow(incoming.remote_address().ip(), Instant::now()) {
                        tracing::debug!("agent connection rate limited");
                        continue;
                    }
                    let Ok(permit) = Arc::clone(&permits).try_acquire_owned() else {
                        tracing::warn!("too many concurrent agent connections");
                        continue;
                    };
                    let context = context.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        match tokio::time::timeout(Duration::from_secs(10), AgentServer::accept_session(incoming)).await {
                            Ok(Ok(session)) => {
                                if let Err(error) = handle_session(session, &context).await {
                                    tracing::warn!(%error, "agent session ended with an error");
                                }
                            }
                            Ok(Err(error)) => tracing::debug!(%error, "agent handshake failed"),
                            Err(_) => tracing::warn!("agent handshake timed out"),
                        }
                    });
                }
                Err(TransportError::EndpointClosed) => break,
                Err(error) => {
                    tracing::warn!(%error, "agent accept failed; continuing");
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            }
        }
    }
    server.shutdown();
    tracing::debug!("agent accept loop stopped");
}

/// Periodically sweeps expired pairing requests.
async fn sweep_loop(registry: Arc<PairingRegistry>, mut shutdown: watch::Receiver<bool>) {
    let mut ticker = tokio::time::interval(SWEEP_INTERVAL);
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => {
                if let Err(error) = registry.sweep_expired(current_time_ms()) {
                    tracing::warn!(%error, "could not sweep expired pairing requests");
                }
            }
        }
    }
}

/// Serves one accepted controller connection.
async fn handle_session(
    mut session: AgentSession,
    context: &SessionContext,
) -> Result<(), AgentError> {
    let peer = context.peer_info();
    let controller =
        match tokio::time::timeout(Duration::from_secs(10), session.handshake(peer)).await {
            Ok(Ok(claimed)) => claimed,
            Ok(Err(error)) => {
                // The handshake already notified the controller with an error.
                tracing::warn!(
                    %error,
                    peer = %session.peer_device_id(),
                    "agent handshake failed"
                );
                return Ok(());
            }
            Err(_) => {
                session.close("handshake timed out");
                return Ok(());
            }
        };
    tracing::info!(
        device_id = %controller.device_id,
        name = %controller.name,
        addr = %session.remote_address(),
        "controller connected"
    );

    context.trust.refresh()?;
    if trusted_certificate(
        &context.trust,
        &controller.device_id,
        session.peer_cert_der(),
    )? {
        return trusted_session(session, &controller, context).await;
    }
    if context.trust.contains(&controller.device_id) {
        session.close("controller certificate changed; pair again");
        return Ok(());
    }
    let outcome = match wait_for_pairing_start(&mut session).await? {
        Some(PairingStart::Request(request_id, nonce)) => {
            pairing_session(
                &mut session,
                &controller,
                Some((request_id, nonce)),
                context,
            )
            .await?
        }
        Some(PairingStart::Invitation(request_id, token)) => {
            redeem_invitation(&mut session, &controller, request_id, token, context).await?
        }
        None => PairingOutcome::Rejected,
    };
    match outcome {
        PairingOutcome::Approved => {
            finish_pairing(&mut session).await;
            Ok(())
        }
        PairingOutcome::Rejected => Ok(()),
    }
}

async fn redeem_invitation(
    session: &mut AgentSession,
    controller: &relay_protocol::PeerInfo,
    request_id: String,
    token: [u8; 32],
    context: &SessionContext,
) -> Result<PairingOutcome, AgentError> {
    let valid_request = !request_id.is_empty()
        && request_id.len() <= 64
        && request_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let store = relay_pairing::invitation::InvitationStore::new(&context.data_dir);
    if !valid_request || !store.consume(&token)? {
        session
            .send(&Message::PairingRejected {
                request_id,
                reason: "Invitation is invalid, expired or already used".into(),
            })
            .await?;
        return Ok(PairingOutcome::Rejected);
    }
    context.trust.add(TrustedDevice {
        device_id: controller.device_id.clone(),
        name: controller.name.clone(),
        os: controller.os.clone(),
        tls_cert_pem: cert_pem_from_der(session.peer_cert_der()),
        endpoint_hint: None,
        manual_endpoint: false,
        paired_at_ms: current_time_ms(),
        protocol_version: PROTOCOL_VERSION,
    })?;
    session
        .send(&Message::PairingApproved {
            request_id,
            device_id: context.identity.device_id().into(),
        })
        .await?;
    tracing::info!(device_id = %controller.device_id, "controller paired using invitation");
    Ok(PairingOutcome::Approved)
}

/// Result of a pairing flow for one controller session.
enum PairingOutcome {
    /// The controller is now trusted; serve it like any paired device.
    Approved,
    /// The pairing was denied, expired or the peer left.
    Rejected,
}

fn trusted_certificate(
    trust: &TrustStore,
    device_id: &str,
    certificate: &[u8],
) -> Result<bool, AgentError> {
    match trust.get(device_id) {
        Some(device) => Ok(cert_der_from_pem(&device.tls_cert_pem)? == certificate),
        None => Ok(false),
    }
}

/// End the TLS connection after one pairing exchange. Give the controller time
/// to receive the approval and close its side before closing the connection.
async fn finish_pairing(session: &mut AgentSession) {
    let _ = tokio::time::timeout(Duration::from_secs(5), session.recv()).await;
    session.close("pairing complete");
}

/// Serves an already-trusted controller: heartbeats and device info.
async fn trusted_session(
    mut session: AgentSession,
    controller: &relay_protocol::PeerInfo,
    context: &SessionContext,
) -> Result<(), AgentError> {
    let mut shutdown = context.shutdown.clone();
    let mut trust_check = tokio::time::interval(Duration::from_secs(2));
    let mut application_started = false;
    loop {
        tokio::select! {
            _ = trust_check.tick() => {
                context.trust.refresh()?;
                if !trusted_certificate(&context.trust, &controller.device_id, session.peer_cert_der())? {
                    session.close("trust revoked");
                    return Ok(());
                }
            }
            _ = shutdown.changed() => {
                let _ = session
                    .send(&Message::Goodbye {
                        reason: "agent shutting down".to_owned(),
                    })
                    .await;
                session.close("agent shutting down");
                break;
            }
            result = session.recv() => match result {
                Ok(Message::Heartbeat { sent_ms }) => {
                    application_started = true;
                    let uptime_ms = context.started.elapsed().as_millis() as u64;
                    let ack = Message::HeartbeatAck { sent_ms, uptime_ms };
                    if session.send(&ack).await.is_err() {
                        break;
                    }
                }
                Ok(Message::DeviceInfoRequest) => {
                    application_started = true;
                    let reply = Message::DeviceInfo {
                        peer: context.peer_info(),
                        hostname: context.system.hostname.clone(),
                    };
                    if session.send(&reply).await.is_err() {
                        break;
                    }
                }
                Ok(Message::DesktopCatalogRequest) => {
                    if application_started || context.restricted_service {
                        session.close("desktop catalog unavailable");
                        break;
                    }
                    #[cfg(feature = "desktop")]
                    let response = match desktop::catalog::available(&context.data_dir, &controller.device_id) {
                        Ok(screens) => Message::DesktopCatalog { screens },
                        Err(error) => {
                            tracing::warn!(%error, "could not read desktop catalog");
                            Message::Error { code: "desktop_catalog_unavailable".into(), message: "Shared screens are unavailable on the host".into() }
                        }
                    };
                    #[cfg(not(feature = "desktop"))]
                    let response = Message::Error { code: "desktop_catalog_unavailable".into(), message: "This agent does not support desktop sharing".into() };
                    let _ = session.send(&response).await;
                    let _ = tokio::time::timeout(Duration::from_secs(5), session.connection().closed()).await;
                    break;
                }
                Ok(Message::ManagementRequest { request }) => {
                    if application_started {
                        session.close("management requires a new connection");
                        break;
                    }
                    if context.restricted_service && !service_allows(&request) {
                        let _ = session.send(&Message::ManagementResponse {
                            response: relay_protocol::management::Response::Error {
                                message: "This operation is unavailable in the non-interactive service".into(),
                            },
                        }).await;
                        let _ = tokio::time::timeout(Duration::from_secs(5), session.connection().closed()).await;
                        break;
                    }
                    if let Err(error) = management::serve(
                        session, request, &context.data_dir, &controller.device_id,
                        Arc::clone(&context.trust), context.shutdown.clone(),
                        Arc::clone(&context.terminal_permits),
                        context.monitor.clone(),
                        context.power_schedule.clone(),
                    ).await {
                        tracing::warn!(%error, "management session ended");
                    }
                    break;
                }
                Ok(Message::PairingRequest { request_id, nonce, .. }) => {
                    if application_started {
                        session.close("pairing requires a new connection");
                        break;
                    }
                    // A trusted controller re-pairing (for example after a
                    // rename): refresh the trust record, then keep serving.
                    let outcome = pairing_session(
                        &mut session,
                        controller,
                        Some((request_id, nonce)),
                        context,
                    )
                    .await?;
                    if matches!(outcome, PairingOutcome::Approved) {
                        finish_pairing(&mut session).await;
                    }
                    break;
                }
                Ok(Message::Goodbye { .. }) => break,
                Ok(other) => {
                    tracing::debug!(
                        kind = other.kind(),
                        "ignoring unexpected message from trusted controller"
                    );
                }
                Err(error) => {
                    tracing::info!(
                        %error,
                        device_id = %controller.device_id,
                        "trusted controller disconnected"
                    );
                    break;
                }
            }
        }
    }
    Ok(())
}

fn service_allows(request: &relay_protocol::management::Request) -> bool {
    use relay_protocol::management::Request;
    matches!(request, Request::Metrics | Request::Monitor)
}

/// Drives the pairing flow for an untrusted (or re-pairing) controller.
///
/// `pending` carries an already-received `(request_id, nonce)` when the
/// caller consumed the [`Message::PairingRequest`] itself; otherwise the
/// flow waits for one.
async fn pairing_session(
    session: &mut AgentSession,
    controller: &relay_protocol::PeerInfo,
    pending: Option<(String, [u8; 32])>,
    context: &SessionContext,
) -> Result<PairingOutcome, AgentError> {
    let (request_id, controller_nonce) = match pending {
        Some(pair) => pair,
        None => return Ok(PairingOutcome::Rejected),
    };
    if request_id.is_empty()
        || request_id.len() > 64
        || !request_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        session.close("invalid pairing request identifier");
        return Ok(PairingOutcome::Rejected);
    }

    // Generate the agent nonce and derive the SAS both sides must see.
    let mut agent_nonce = [0u8; 32];
    use rand::Rng as _;
    rand::rng().fill_bytes(&mut agent_nonce);
    let sas = derive_sas(
        &controller.device_id,
        context.identity.device_id(),
        &session.channel_binding()?,
        PROTOCOL_VERSION,
    );

    let pairing = match context.registry.submit(PendingPairingRequest {
        controller_device_id: controller.device_id.clone(),
        controller_name: controller.name.clone(),
        controller_nonce,
        agent_nonce,
        short_auth_string: sas.clone(),
    }) {
        Ok(pairing) => pairing,
        Err(error) => {
            tracing::warn!(%error, "pairing request rejected at submit");
            let _ = session
                .send(&Message::PairingRejected {
                    request_id,
                    reason: error.to_string(),
                })
                .await;
            return Ok(PairingOutcome::Rejected);
        }
    };

    let _ = session
        .send(&Message::PairingOffer {
            request_id: request_id.clone(),
            nonce: agent_nonce,
        })
        .await;

    tracing::info!(
        request_id = %pairing.request_id,
        controller = %controller.name,
        "pairing request awaiting approval; approve with `relay-agent pair approve {}`",
        pairing.request_id
    );

    let expires_at_ms = pairing.expires_at_ms;
    let mut shutdown = context.shutdown.clone();
    let mut ticker = tokio::time::interval(PAIRING_POLL_INTERVAL);

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                session.close("agent shutting down");
                return Ok(PairingOutcome::Rejected);
            }
            _ = ticker.tick() => {
                if let Err(error) = context.registry.poll() {
                    tracing::warn!(%error, "pairing registry poll failed");
                    continue;
                }
                let Some(current) = context.registry.get(&pairing.request_id) else {
                    // Completed or swept elsewhere; nothing left to do.
                    return Ok(PairingOutcome::Rejected);
                };
                tracing::debug!(
                    status = ?current.status,
                    confirmed = current.controller_confirmed,
                    "pairing: polled registry"
                );
                match current.status {
                    PairingStatus::Approved if context.registry.is_complete(&current) => {
                        let device = TrustedDevice {
                            device_id: controller.device_id.clone(),
                            name: controller.name.clone(),
                            os: controller.os.clone(),
                            tls_cert_pem: cert_pem_from_der(session.peer_cert_der()),
                            endpoint_hint: Some(session.remote_address().to_string()),
                            manual_endpoint: false,
                            paired_at_ms: current_time_ms(),
                            protocol_version: PROTOCOL_VERSION,
                        };
                        context.trust.add(device)?;
                        // No subscriber is expected for ordinary pair-only approvals.
                        let _ = context.paired.send((pairing.request_id.clone(), controller.device_id.clone()));
                        let _ = context.registry.complete(&pairing.request_id);
                        let _ = session
                            .send(&Message::PairingApproved {
                                request_id: request_id.clone(),
                                device_id: context.identity.device_id().to_owned(),
                            })
                            .await;
                        tracing::info!(
                            device_id = %controller.device_id,
                            "controller paired and trusted"
                        );
                        return Ok(PairingOutcome::Approved);
                    }
                    PairingStatus::Approved => {
                        // Waiting for the controller's SAS confirmation.
                    }
                    PairingStatus::Denied => {
                        let _ = context.registry.complete(&pairing.request_id);
                        let _ = session
                            .send(&Message::PairingRejected {
                                request_id: request_id.clone(),
                                reason: "denied on the agent".to_owned(),
                            })
                            .await;
                        tracing::info!(
                            device_id = %controller.device_id,
                            "pairing request denied"
                        );
                        return Ok(PairingOutcome::Rejected);
                    }
                    PairingStatus::Expired => {
                        let _ = context.registry.complete(&pairing.request_id);
                        let _ = session
                            .send(&Message::PairingRejected {
                                request_id: request_id.clone(),
                                reason: "pairing code expired".to_owned(),
                            })
                            .await;
                        return Ok(PairingOutcome::Rejected);
                    }
                    PairingStatus::AwaitingApproval => {
                        if current_time_ms() > expires_at_ms.saturating_add(30_000) {
                            // The code expired while the file was not swept.
                            let _ = session
                                .send(&Message::PairingRejected {
                                    request_id: request_id.clone(),
                                    reason: "pairing code expired".to_owned(),
                                })
                                .await;
                            return Ok(PairingOutcome::Rejected);
                        }
                    }
                }
            }
            result = session.recv() => match result {
                Ok(Message::PairingConfirm { request_id: confirmed }) if confirmed == request_id => {
                    tracing::debug!("pairing: controller confirmed the SAS");
                    if let Err(error) = context.registry.mark_confirmed(&pairing.request_id) {
                        tracing::warn!(%error, "could not record controller confirmation");
                        let _ = session
                            .send(&Message::PairingRejected {
                                request_id: request_id.clone(),
                                reason: error.to_string(),
                            })
                            .await;
                        return Ok(PairingOutcome::Rejected);
                    }
                }
                Ok(Message::Goodbye { .. }) => return Ok(PairingOutcome::Rejected),
                Ok(other) => {
                    tracing::debug!(
                        kind = other.kind(),
                        "ignoring unexpected message during pairing"
                    );
                }
                Err(error) => {
                    tracing::info!(%error, "controller disconnected during pairing");
                    return Ok(PairingOutcome::Rejected);
                }
            }
        }
    }
}

/// Waits for the controller's [`Message::PairingRequest`].
///
/// Returns `None` when the controller disconnects first.
enum PairingStart {
    Request(String, [u8; 32]),
    Invitation(String, [u8; 32]),
}

async fn wait_for_pairing_start(
    session: &mut AgentSession,
) -> Result<Option<PairingStart>, AgentError> {
    // The approval window starts only after a valid pairing request arrives.
    let timeout = tokio::time::sleep(Duration::from_secs(10));
    tokio::pin!(timeout);
    loop {
        tokio::select! {
            result = session.recv() => match result {
                Ok(Message::PairingRequest { request_id, nonce, .. }) => {
                    return Ok(Some(PairingStart::Request(request_id, nonce)));
                }
                Ok(Message::PairingInvitation { request_id, token }) => {
                    return Ok(Some(PairingStart::Invitation(request_id, token)));
                }
                Ok(Message::Goodbye { .. }) => return Ok(None),
                Ok(other) => {
                    tracing::debug!(
                        kind = other.kind(),
                        "ignoring unexpected message before pairing request"
                    );
                }
                Err(error) => {
                    tracing::info!(%error, "controller disconnected before pairing request");
                    return Ok(None);
                }
            },
            _ = &mut timeout => {
                let _ = session
                    .send(&Message::Error {
                        code: "pairing_timeout".to_owned(),
                        message: "no pairing request received".to_owned(),
                    })
                    .await;
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod service_policy_tests {
    use super::*;
    use relay_protocol::management::{PowerAction, Request, TerminalShell};

    #[test]
    fn trusted_identity_requires_the_exact_paired_certificate() {
        let directory = tempfile::tempdir().unwrap();
        let trust = TrustStore::open(TrustStore::in_directory(directory.path())).unwrap();
        let peer = DeviceIdentity::generate().unwrap();
        let other = DeviceIdentity::generate().unwrap();
        trust
            .add(TrustedDevice {
                device_id: peer.device_id().into(),
                name: "test".into(),
                os: "linux".into(),
                tls_cert_pem: peer.cert_pem().into(),
                endpoint_hint: None,
                manual_endpoint: false,
                paired_at_ms: 0,
                protocol_version: PROTOCOL_VERSION,
            })
            .unwrap();
        assert!(trusted_certificate(&trust, peer.device_id(), peer.cert_der()).unwrap());
        assert!(!trusted_certificate(&trust, peer.device_id(), other.cert_der()).unwrap());
        assert!(!trusted_certificate(&trust, other.device_id(), other.cert_der()).unwrap());
    }

    #[test]
    fn service_never_allows_interactive_or_disruptive_operations() {
        assert!(service_allows(&Request::Metrics));
        assert!(service_allows(&Request::Monitor));
        for request in [
            Request::Terminal,
            Request::InteractiveTerminal {
                shell: TerminalShell::Default,
                rows: 24,
                cols: 80,
            },
            Request::Power {
                action: PowerAction::Shutdown,
            },
            Request::Processes,
            Request::TerminateProcess {
                pid: 42,
                started: "1".into(),
            },
            Request::PowerCapabilities,
        ] {
            assert!(!service_allows(&request));
        }
    }
}
