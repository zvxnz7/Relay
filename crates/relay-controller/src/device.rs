//! Per-device connection state machine.
//!
//! One task per discovered device owns its lifecycle:
//!
//! - **Waiting** (unpaired or broken pin): reacts to [`DeviceCommand`]s.
//!   [`DeviceCommand::Pair`] runs the SAS pairing flow over a pairing-mode
//!   connection and pins the agent certificate into the trust store.
//! - **Paired**: connects with the pinned certificate, heartbeats the agent
//!   and reconnects with bounded exponential backoff after failures. A
//!   changed identity fails terminally and requires re-pairing.
//!
//! Every state change updates the shared [`DeviceView`] map and broadcasts a
//! [`DeviceEvent`]. The current endpoint is always read from the shared map
//! so mDNS endpoint changes are picked up on the next attempt.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, mpsc, watch};

use relay_discovery::DiscoveredDevice;
use relay_identity::{DeviceIdentity, cert_der_from_pem, cert_pem_from_der};
use relay_pairing::{TrustStore, TrustedDevice, current_time_ms};
use relay_protocol::{Message, PROTOCOL_VERSION, PeerInfo};
use relay_transport::{ClientTransport, ConnectMode, RelayConnection};

use crate::{ConnectionState, ControllerConfig, DeviceCommand, DeviceEvent, DeviceView};

/// How long a single connect attempt may take before it is abandoned.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the controller waits for the agent's [`Message::PairingOffer`].
const PAIRING_OFFER_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the controller waits for the user to confirm the SAS.
const PAIRING_CONFIRM_TIMEOUT: Duration = Duration::from_secs(180);

/// How long the controller waits for agent-side approval after confirming.
const PAIRING_APPROVAL_TIMEOUT: Duration = Duration::from_secs(180);

/// Shared state handed to every device task.
#[derive(Clone)]
pub struct DeviceContext {
    /// The controller's persistent identity.
    pub identity: Arc<DeviceIdentity>,
    /// The controller's trust store (shared with the UI via the runtime).
    pub trust: Arc<TrustStore>,
    /// Broadcast channel for device events.
    pub events: broadcast::Sender<DeviceEvent>,
    /// The shared device snapshot map the UI reads.
    pub views: Arc<Mutex<HashMap<String, DeviceView>>>,
    pub(crate) manual: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
    /// Runtime configuration (heartbeats, backoff bounds).
    pub config: ControllerConfig,
    /// When the controller runtime started (for uptime figures).
    pub started: Instant,
    /// Shutdown signal.
    pub shutdown: watch::Receiver<bool>,
}

impl DeviceContext {
    /// The controller's [`PeerInfo`] as announced during handshake.
    #[must_use]
    pub fn peer_info(&self) -> PeerInfo {
        PeerInfo {
            device_id: self.identity.device_id().to_owned(),
            name: hostname::get()
                .ok()
                .and_then(|name| name.into_string().ok())
                .unwrap_or_else(|| "Relay controller".to_owned()),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            agent_version: env!("CARGO_PKG_VERSION").to_owned(),
            uptime_ms: self.started.elapsed().as_millis() as u64,
        }
    }

    /// The endpoint currently advertised for `device_id`, if known.
    #[must_use]
    pub fn endpoint(&self, device_id: &str) -> Option<String> {
        if let Ok(manual) = self.manual.lock()
            && let Some(device) = manual.get(device_id)
        {
            return Some(device.endpoint.clone());
        }
        self.views
            .lock()
            .ok()
            .and_then(|views| views.get(device_id).map(|view| view.endpoint.clone()))
    }

    /// Refreshes the untrusted claims (name, endpoint) of `view` from the
    /// shared map, which the discovery watcher keeps current.
    fn refresh_claims(&self, view: &mut DeviceView) {
        if let Ok(views) = self.views.lock()
            && let Some(current) = views.get(&view.device_id)
        {
            view.name = current.name.clone();
            view.endpoint = current.endpoint.clone();
            view.internet = current.internet;
        }
    }

    /// Records `view` in the shared map and broadcasts `event`.
    ///
    /// The discovery watcher owns the untrusted claims (name, endpoint, os,
    /// arch, agent version); a task report must not clobber fresher claim
    /// values with its local copy, so existing claims win here.
    fn report(&self, view: &DeviceView, event: DeviceEvent) {
        let mut event = event;
        if let Ok(mut views) = self.views.lock() {
            let merged = match views.get(&view.device_id) {
                Some(existing) => DeviceView {
                    name: existing.name.clone(),
                    endpoint: existing.endpoint.clone(),
                    internet: existing.internet,
                    os: existing.os.clone(),
                    arch: existing.arch.clone(),
                    agent_version: existing.agent_version.clone(),
                    ..view.clone()
                },
                None => view.clone(),
            };
            views.insert(merged.device_id.clone(), merged.clone());
            match &mut event {
                DeviceEvent::Added { device } | DeviceEvent::Updated { device } => {
                    *device = merged;
                }
                DeviceEvent::Removed { .. } => {}
            }
        }
        let _ = self.events.send(event);
    }
}

/// What the waiting phase ended with.
enum WaitingOutcome {
    /// Pairing succeeded; the device is trusted.
    Paired,
    /// Keep waiting (a pairing attempt was cancelled or failed).
    Continue,
    /// The runtime is shutting down.
    Shutdown,
}

/// What the paired phase ended with.
enum PairedOutcome {
    /// The agent's identity changed; re-pairing is required.
    IdentityChanged,
    /// The user disconnected; stay discovered.
    Disconnect,
    /// The user asked to re-pair immediately.
    Repair,
    /// Trust was revoked.
    Forget,
    /// The runtime is shutting down.
    Shutdown,
}

/// What a connected session ended with.
enum ServeOutcome {
    /// The connection was lost; reconnect with backoff.
    Lost,
    /// The user disconnected gracefully.
    Disconnect,
    /// The user asked to re-pair.
    Repair,
    /// Trust was revoked.
    Forget,
    /// The runtime is shutting down.
    Shutdown,
}

/// What the pairing flow ended with.
enum PairingOutcome {
    /// Pairing completed and the agent certificate is pinned.
    Paired,
    /// The user cancelled.
    Cancelled,
    /// Pairing failed terminally; the message explains why.
    Failed(String),
}

/// The stage one device is in.
enum Stage {
    /// Waiting for user action; optionally pairing immediately.
    Waiting { pair_now: bool },
    /// Paired: managing a pinned connection.
    Paired,
}

/// Runs the state machine for one discovered device until shutdown.
pub(crate) async fn run_device_task(
    discovered: DiscoveredDevice,
    mut context: DeviceContext,
    mut commands: mpsc::Receiver<DeviceCommand>,
) {
    let device_id = discovered.device_id.clone();
    let trusted = context.trust.contains(&device_id);
    let mut view = DeviceView {
        internet: discovered.fullname == "internet",
        device_id: device_id.clone(),
        name: discovered.name.clone(),
        os: discovered.os.clone(),
        arch: discovered.arch.clone(),
        agent_version: discovered.agent_version.clone(),
        endpoint: discovered.endpoint.clone(),
        trusted,
        state: ConnectionState::Discovered,
        pairing_code: None,
        detail: None,
    };

    // Trusted devices start paired (auto-connect); everyone else waits.
    let mut stage = if trusted {
        Stage::Paired
    } else {
        Stage::Waiting { pair_now: false }
    };

    loop {
        let next = match stage {
            Stage::Paired => match run_paired(&context, &mut view, &mut commands).await {
                PairedOutcome::IdentityChanged => {
                    view.state = ConnectionState::Failed;
                    view.detail = Some("device identity changed; re-pair required".to_owned());
                    view.pairing_code = None;
                    context.report(
                        &view,
                        DeviceEvent::Updated {
                            device: view.clone(),
                        },
                    );
                    Stage::Waiting { pair_now: false }
                }
                PairedOutcome::Disconnect => {
                    view.state = ConnectionState::Discovered;
                    view.detail = None;
                    context.report(
                        &view,
                        DeviceEvent::Updated {
                            device: view.clone(),
                        },
                    );
                    Stage::Waiting { pair_now: false }
                }
                PairedOutcome::Repair => Stage::Waiting { pair_now: true },
                PairedOutcome::Forget => {
                    view.trusted = false;
                    view.state = ConnectionState::Discovered;
                    view.detail = None;
                    context.report(
                        &view,
                        DeviceEvent::Updated {
                            device: view.clone(),
                        },
                    );
                    Stage::Waiting { pair_now: false }
                }
                PairedOutcome::Shutdown => break,
            },
            Stage::Waiting { pair_now } => {
                let outcome = if pair_now {
                    match run_pairing(&context, &mut view, &mut commands).await {
                        PairingOutcome::Paired => WaitingOutcome::Paired,
                        PairingOutcome::Cancelled => {
                            apply_pairing_failure(&context, &mut view, None);
                            WaitingOutcome::Continue
                        }
                        PairingOutcome::Failed(detail) => {
                            apply_pairing_failure(&context, &mut view, Some(detail));
                            WaitingOutcome::Continue
                        }
                    }
                } else {
                    run_waiting(&context, &mut view, &mut commands).await
                };
                match outcome {
                    WaitingOutcome::Paired => {
                        view.trusted = true;
                        view.state = ConnectionState::Connected;
                        view.pairing_code = None;
                        view.detail = None;
                        context.report(
                            &view,
                            DeviceEvent::Updated {
                                device: view.clone(),
                            },
                        );
                        Stage::Paired
                    }
                    WaitingOutcome::Continue => Stage::Waiting { pair_now: false },
                    WaitingOutcome::Shutdown => {
                        if *context.shutdown.borrow_and_update() {
                            break;
                        }
                        Stage::Waiting { pair_now: false }
                    }
                }
            }
        };
        stage = next;
    }
    tracing::debug!(%device_id, "device task stopped");
}

/// Records a failed (or cancelled) pairing attempt on the view and reports it.
fn apply_pairing_failure(context: &DeviceContext, view: &mut DeviceView, detail: Option<String>) {
    view.state = ConnectionState::Discovered;
    view.detail = detail;
    view.pairing_code = None;
    context.report(
        view,
        DeviceEvent::Updated {
            device: view.clone(),
        },
    );
}

/// The wait loop for unpaired (or re-pairable) devices.
async fn run_waiting(
    context: &DeviceContext,
    view: &mut DeviceView,
    commands: &mut mpsc::Receiver<DeviceCommand>,
) -> WaitingOutcome {
    let mut shutdown = context.shutdown.clone();
    loop {
        tokio::select! {
            _ = shutdown.changed() => return WaitingOutcome::Shutdown,
            command = commands.recv() => match command {
                None => return WaitingOutcome::Shutdown,
                Some(DeviceCommand::Retry) if context.trust.contains(&view.device_id) => {
                    return WaitingOutcome::Paired;
                }
                Some(DeviceCommand::Pair) => {
                    match run_pairing(context, view, commands).await {
                        PairingOutcome::Paired => return WaitingOutcome::Paired,
                        PairingOutcome::Cancelled => {
                            apply_pairing_failure(context, view, None);
                        }
                        PairingOutcome::Failed(detail) => {
                            apply_pairing_failure(context, view, Some(detail));
                        }
                    }
                }
                Some(DeviceCommand::Forget) => {
                    view.trusted = false;
                    context.report(view, DeviceEvent::Updated { device: view.clone() });
                }
                Some(_) => {}
            }
        }
    }
}

/// Runs the pairing flow for a device over a pairing-mode connection.
async fn run_pairing(
    context: &DeviceContext,
    view: &mut DeviceView,
    commands: &mut mpsc::Receiver<DeviceCommand>,
) -> PairingOutcome {
    context.refresh_claims(view);
    let Some(endpoint) = context
        .endpoint(&view.device_id)
        .or_else(|| Some(view.endpoint.clone()))
    else {
        return PairingOutcome::Failed("no endpoint advertised".to_owned());
    };
    let addr: SocketAddr = match endpoint.parse() {
        Ok(addr) => addr,
        Err(error) => {
            return PairingOutcome::Failed(format!("unusable endpoint: {error}"));
        }
    };

    // 1. Connect in pairing mode (any agent certificate is accepted).
    view.state = ConnectionState::Connecting;
    view.detail = None;
    context.report(
        view,
        DeviceEvent::Updated {
            device: view.clone(),
        },
    );

    let client = match ClientTransport::new(local_bind(addr)) {
        Ok(client) => client,
        Err(error) => return PairingOutcome::Failed(format!("client bind: {error}")),
    };
    let mut connection = match tokio::time::timeout(
        CONNECT_TIMEOUT,
        client.connect(&context.identity, addr, ConnectMode::Pairing),
    )
    .await
    {
        Ok(Ok(connection)) => connection,
        Ok(Err(error)) => {
            return PairingOutcome::Failed(format!("connect failed: {error}"));
        }
        Err(_) => return PairingOutcome::Failed("connect timed out".to_owned()),
    };

    if connection.peer_device_id() != view.device_id {
        connection.close("advertised identity mismatch");
        return PairingOutcome::Failed(
            "The address does not match the advertised device identity".into(),
        );
    }

    // 2. Handshake; the transport cross-checks claims against the certificate.
    let agent = match connection.handshake(context.peer_info()).await {
        Ok(agent) => agent,
        Err(error) => return PairingOutcome::Failed(format!("handshake failed: {error}")),
    };
    view.name = agent.name.clone();
    view.os = agent.os.clone();
    view.arch = agent.arch.clone();
    view.agent_version = agent.agent_version.clone();

    // 3. Send the pairing request with a fresh controller nonce.
    let request_id = generate_request_id();
    let mut controller_nonce = [0u8; 32];
    use rand::Rng as _;
    rand::rng().fill_bytes(&mut controller_nonce);

    if connection
        .send(&Message::PairingRequest {
            request_id: request_id.clone(),
            nonce: controller_nonce,
            peer: context.peer_info(),
        })
        .await
        .is_err()
    {
        return PairingOutcome::Failed("lost the connection while pairing".to_owned());
    }

    view.state = ConnectionState::Pairing;
    context.report(
        view,
        DeviceEvent::Updated {
            device: view.clone(),
        },
    );

    // 4. Wait for the agent's offer carrying its nonce.
    let _agent_nonce = {
        let timeout = tokio::time::sleep(PAIRING_OFFER_TIMEOUT);
        tokio::pin!(timeout);
        let mut shutdown = context.shutdown.clone();
        loop {
            tokio::select! {
                _ = shutdown.changed() => return PairingOutcome::Cancelled,
                _ = &mut timeout => {
                    return PairingOutcome::Failed("the agent did not answer".to_owned());
                }
                command = commands.recv() => match command {
                    Some(DeviceCommand::CancelPairing) | None => {
                        return PairingOutcome::Cancelled;
                    }
                    Some(_) => {}
                },
                result = connection.recv() => match result {
                    Ok(Message::PairingOffer { request_id: offered, nonce })
                        if offered == request_id => break nonce,
                    Ok(Message::PairingRejected { reason, .. }) => {
                        return PairingOutcome::Failed(reason);
                    }
                    Ok(Message::Goodbye { .. }) | Err(_) => {
                        return PairingOutcome::Failed("the agent disconnected".to_owned());
                    }
                    Ok(_) => {}
                }
            }
        }
    };

    // 5. Derive the short authentication string both sides must display.
    let binding = match connection.channel_binding() {
        Ok(binding) => binding,
        Err(error) => return PairingOutcome::Failed(error.to_string()),
    };
    let sas = relay_pairing::derive_sas(
        context.identity.device_id(),
        &agent.device_id,
        &binding,
        PROTOCOL_VERSION,
    );
    view.pairing_code = Some(sas.clone());
    context.report(
        view,
        DeviceEvent::Updated {
            device: view.clone(),
        },
    );
    tracing::info!(device_id = %agent.device_id, "pairing awaits local confirmation");

    // 6. Wait for the user to confirm the SAS matches on both sides.
    tracing::debug!("pairing: waiting for user confirmation");
    {
        let timeout = tokio::time::sleep(PAIRING_CONFIRM_TIMEOUT);
        tokio::pin!(timeout);
        let mut shutdown = context.shutdown.clone();
        loop {
            tokio::select! {
                _ = shutdown.changed() => return PairingOutcome::Cancelled,
                _ = &mut timeout => {
                    return PairingOutcome::Failed("confirmation timed out".to_owned());
                }
                command = commands.recv() => match command {
                    Some(DeviceCommand::ConfirmPairing) => {
                        tracing::debug!("pairing: confirmation received");
                        break;
                    }
                    Some(DeviceCommand::CancelPairing) | None => {
                        return PairingOutcome::Cancelled;
                    }
                    Some(_) => {}
                },
                result = connection.recv() => match result {
                    Ok(Message::PairingRejected { reason, .. }) => {
                        return PairingOutcome::Failed(reason);
                    }
                    Ok(Message::Goodbye { .. }) | Err(_) => {
                        return PairingOutcome::Failed("the agent disconnected".to_owned());
                    }
                    Ok(_) => {}
                }
            }
        }
    }

    tracing::debug!("pairing: sending confirmation to the agent");
    if connection
        .send(&Message::PairingConfirm {
            request_id: request_id.clone(),
        })
        .await
        .is_err()
    {
        return PairingOutcome::Failed("lost the connection while pairing".to_owned());
    }

    // 7. Wait for the agent's approval (its local CLI approves out of band).
    tracing::debug!("pairing: waiting for agent approval");
    let outcome = {
        let timeout = tokio::time::sleep(PAIRING_APPROVAL_TIMEOUT);
        tokio::pin!(timeout);
        let mut shutdown = context.shutdown.clone();
        loop {
            tokio::select! {
                _ = shutdown.changed() => break PairingOutcome::Cancelled,
                _ = &mut timeout => {
                    break PairingOutcome::Failed("approval timed out".to_owned());
                }
                command = commands.recv() => match command {
                    Some(DeviceCommand::CancelPairing) | None => {
                        break PairingOutcome::Cancelled;
                    }
                    Some(_) => {}
                },
                result = connection.recv() => match result {
                    Ok(Message::PairingApproved { request_id: approved, .. })
                        if approved == request_id => break PairingOutcome::Paired,
                    Ok(Message::PairingRejected { reason, .. }) => {
                        break PairingOutcome::Failed(reason);
                    }
                    Ok(Message::Goodbye { .. }) | Err(_) => {
                        break PairingOutcome::Failed("the agent disconnected".to_owned());
                    }
                    Ok(_) => {}
                }
            }
        }
    };

    // 8. Pin the agent certificate into the trust store.
    if let PairingOutcome::Paired = outcome {
        let device = TrustedDevice {
            device_id: agent.device_id.clone(),
            name: agent.name.clone(),
            os: agent.os.clone(),
            tls_cert_pem: cert_pem_from_der(connection.peer_cert_der()),
            endpoint_hint: (!context.manual.lock().is_ok_and(|devices| {
                devices
                    .get(&view.device_id)
                    .is_some_and(|device| device.fullname == "internet")
            }))
            .then(|| addr.to_string()),
            manual_endpoint: context
                .manual
                .lock()
                .map(|devices| {
                    devices
                        .get(&view.device_id)
                        .is_some_and(|device| device.fullname != "internet")
                })
                .unwrap_or(false),
            paired_at_ms: current_time_ms(),
            protocol_version: PROTOCOL_VERSION,
        };
        if let Err(error) = context.trust.add(device) {
            return PairingOutcome::Failed(format!("could not save trust: {error}"));
        }
        let _ = connection
            .send(&Message::Goodbye {
                reason: "pairing complete".to_owned(),
            })
            .await;
        connection.close("pairing complete");
        // The Paired stage establishes the pinned connection next.
    }
    outcome
}

/// The paired phase: pinned connect, heartbeat serving and bounded backoff.
async fn run_paired(
    context: &DeviceContext,
    view: &mut DeviceView,
    commands: &mut mpsc::Receiver<DeviceCommand>,
) -> PairedOutcome {
    let mut attempt: u32 = 0;
    'connect: loop {
        context.refresh_claims(view);
        let Some(trusted) = context.trust.get(&view.device_id) else {
            return PairedOutcome::Forget;
        };
        let pinned_der = match cert_der_from_pem(&trusted.tls_cert_pem) {
            Ok(der) => der,
            Err(_) => return PairedOutcome::Forget,
        };
        let Some(endpoint) = context.endpoint(&view.device_id) else {
            view.state = ConnectionState::Failed;
            view.detail = Some("no endpoint advertised".to_owned());
            context.report(
                view,
                DeviceEvent::Updated {
                    device: view.clone(),
                },
            );
            return PairedOutcome::Disconnect;
        };
        let addr: SocketAddr = match endpoint.parse() {
            Ok(addr) => addr,
            Err(error) => {
                view.state = ConnectionState::Failed;
                view.detail = Some(format!("unusable endpoint: {error}"));
                context.report(
                    view,
                    DeviceEvent::Updated {
                        device: view.clone(),
                    },
                );
                return PairedOutcome::Disconnect;
            }
        };
        tracing::debug!(
            device_id = %view.device_id,
            attempt,
            %endpoint,
            "paired: connecting"
        );

        view.state = if attempt == 0 {
            ConnectionState::Connecting
        } else {
            ConnectionState::Reconnecting
        };
        view.detail = None;
        context.report(
            view,
            DeviceEvent::Updated {
                device: view.clone(),
            },
        );

        let client = match ClientTransport::new(local_bind(addr)) {
            Ok(client) => client,
            Err(error) => {
                view.state = ConnectionState::Failed;
                view.detail = Some(format!("client bind: {error}"));
                context.report(
                    view,
                    DeviceEvent::Updated {
                        device: view.clone(),
                    },
                );
                return PairedOutcome::Disconnect;
            }
        };
        let connect = tokio::time::timeout(
            CONNECT_TIMEOUT,
            client.connect(
                &context.identity,
                addr,
                ConnectMode::Pinned {
                    cert_der: &pinned_der,
                },
            ),
        );
        tokio::pin!(connect);
        let mut endpoint_check = tokio::time::interval(Duration::from_millis(250));
        let mut shutdown = context.shutdown.clone();
        let connected = loop {
            tokio::select! {
                result = &mut connect => break result,
                _ = endpoint_check.tick() => {
                    if context.endpoint(&view.device_id).as_deref() != Some(endpoint.as_str()) {
                        continue 'connect;
                    }
                    if !context.trust.contains(&view.device_id) {
                        return PairedOutcome::Forget;
                    }
                }
                _ = shutdown.changed() => return PairedOutcome::Shutdown,
                command = commands.recv() => match command {
                    None => return PairedOutcome::Shutdown,
                    Some(DeviceCommand::Disconnect) => return PairedOutcome::Disconnect,
                    Some(DeviceCommand::Forget) => return PairedOutcome::Forget,
                    Some(DeviceCommand::Pair) => return PairedOutcome::Repair,
                    Some(DeviceCommand::Retry) => continue 'connect,
                    Some(_) => {}
                }
            }
        };

        let failed = match connected {
            Ok(Ok(mut connection)) => {
                // Complete the application handshake: the agent expects
                // Hello first and cross-checks the claimed identity
                // against the presented certificate.
                match tokio::time::timeout(
                    Duration::from_secs(10),
                    connection.handshake(context.peer_info()),
                )
                .await
                {
                    Ok(Ok(agent_peer)) => {
                        view.name = agent_peer.name.clone();
                        view.os = agent_peer.os.clone();
                        view.arch = agent_peer.arch.clone();
                        view.agent_version = agent_peer.agent_version.clone();
                        attempt = 0;
                        view.state = ConnectionState::Connected;
                        view.detail = None;
                        context.report(
                            view,
                            DeviceEvent::Updated {
                                device: view.clone(),
                            },
                        );
                        match serve_connected(&mut connection, context, view, commands).await {
                            ServeOutcome::Lost => None, // reconnect below
                            ServeOutcome::Disconnect => return PairedOutcome::Disconnect,
                            ServeOutcome::Repair => return PairedOutcome::Repair,
                            ServeOutcome::Forget => return PairedOutcome::Forget,
                            ServeOutcome::Shutdown => return PairedOutcome::Shutdown,
                        }
                    }
                    Ok(Err(error)) if error.is_identity_change() => {
                        return PairedOutcome::IdentityChanged;
                    }
                    Ok(Err(error)) => Some(format!("handshake failed: {error}")),
                    Err(_) => Some("handshake timed out".to_owned()),
                }
            }
            Ok(Err(error)) if error.is_identity_change() => {
                return PairedOutcome::IdentityChanged;
            }
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some("connect timed out".to_owned()),
        };

        // Transient failure: bounded exponential backoff, then retry.
        attempt += 1;
        let delay = backoff_delay(&context.config, attempt);
        view.state = ConnectionState::Reconnecting;
        view.detail = Some(match failed {
            Some(detail) => format!("retry {attempt} in {}s: {detail}", delay.as_secs()),
            None => format!("retry {attempt} in {}s", delay.as_secs()),
        });
        context.report(
            view,
            DeviceEvent::Updated {
                device: view.clone(),
            },
        );

        let mut shutdown = context.shutdown.clone();
        let sleep = tokio::time::sleep(delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = sleep.as_mut() => break,
                _ = shutdown.changed() => return PairedOutcome::Shutdown,
                command = commands.recv() => match command {
                    None => return PairedOutcome::Shutdown,
                    Some(DeviceCommand::Retry) => break,
                    Some(DeviceCommand::Disconnect) => return PairedOutcome::Disconnect,
                    Some(DeviceCommand::Forget) => return PairedOutcome::Forget,
                    Some(_) => {}
                }
            }
        }
    }
}

/// Bounded exponential backoff: `min * 2^(attempt-1)`, capped at `max`.
fn backoff_delay(config: &ControllerConfig, attempt: u32) -> Duration {
    let exponent = attempt.saturating_sub(1).min(32);
    let delay = config
        .reconnect_min
        .saturating_mul(2u32.saturating_pow(exponent));
    delay.min(config.reconnect_max)
}

/// Serves a connected, paired device: heartbeats and control messages.
async fn serve_connected(
    connection: &mut RelayConnection,
    context: &DeviceContext,
    view: &mut DeviceView,
    commands: &mut mpsc::Receiver<DeviceCommand>,
) -> ServeOutcome {
    let mut shutdown = context.shutdown.clone();
    let mut heartbeat = tokio::time::interval(context.config.heartbeat_interval);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                let _ = connection
                    .send(&Message::Goodbye {
                        reason: "controller shutting down".to_owned(),
                    })
                    .await;
                connection.close("controller shutting down");
                return ServeOutcome::Shutdown;
            }
            _ = heartbeat.tick() => {
                if !context.trust.contains(&view.device_id) {
                    connection.close("trust revoked");
                    return ServeOutcome::Forget;
                }
                match send_and_await_ack(connection, context, commands).await {
                    HeartbeatWait::Acked => {}
                    HeartbeatWait::Lost => return ServeOutcome::Lost,
                    HeartbeatWait::Disconnect => return ServeOutcome::Disconnect,
                    HeartbeatWait::Repair => return ServeOutcome::Repair,
                    HeartbeatWait::Forget => return ServeOutcome::Forget,
                    HeartbeatWait::Shutdown => return ServeOutcome::Shutdown,
                }
            }
            result = connection.recv() => match result {
                Ok(Message::HeartbeatAck { .. }) => {}
                // A remote shutdown is a lost connection. Keep the paired
                // device reconnecting when the agent returns.
                Ok(Message::Goodbye { .. }) => return ServeOutcome::Lost,
                Ok(Message::Error { code, message }) if code == "identity_changed" => {
                    view.detail = Some(message.clone());
                    context.report(view, DeviceEvent::Updated { device: view.clone() });
                    return ServeOutcome::Lost;
                }
                Ok(other) => {
                    tracing::debug!(kind = other.kind(), "ignoring unexpected message");
                }
                Err(error) => {
                    if error.is_identity_change() {
                        view.detail = Some("device identity changed".to_owned());
                        context.report(view, DeviceEvent::Updated { device: view.clone() });
                    }
                    return ServeOutcome::Lost;
                }
            },
            command = commands.recv() => match command {
                None => return ServeOutcome::Shutdown,
                Some(DeviceCommand::Disconnect) => {
                    let _ = connection
                        .send(&Message::Goodbye {
                            reason: "disconnected by user".to_owned(),
                        })
                        .await;
                    connection.close("disconnected by user");
                    return ServeOutcome::Disconnect;
                }
                Some(DeviceCommand::Forget) => {
                    let _ = connection
                        .send(&Message::Goodbye {
                            reason: "trust revoked".to_owned(),
                        })
                        .await;
                    connection.close("trust revoked");
                    return ServeOutcome::Forget;
                }
                Some(DeviceCommand::Pair) => {
                    let _ = connection
                        .send(&Message::Goodbye {
                            reason: "re-pairing".to_owned(),
                        })
                        .await;
                    connection.close("re-pairing");
                    return ServeOutcome::Repair;
                }
                Some(_) => {}
            }
        }
    }
}

/// What waiting for a heartbeat acknowledgement ended with.
enum HeartbeatWait {
    /// The agent answered in time.
    Acked,
    /// No answer within the timeout, or the connection broke.
    Lost,
    /// The user disconnected.
    Disconnect,
    /// The user asked to re-pair.
    Repair,
    /// Trust was revoked.
    Forget,
    /// The runtime is shutting down.
    Shutdown,
}

/// Sends one heartbeat and waits for the acknowledgement, honouring commands
/// and shutdown.
async fn send_and_await_ack(
    connection: &mut RelayConnection,
    context: &DeviceContext,
    commands: &mut mpsc::Receiver<DeviceCommand>,
) -> HeartbeatWait {
    let sent_ms = current_time_ms();
    if connection
        .send(&Message::Heartbeat { sent_ms })
        .await
        .is_err()
    {
        return HeartbeatWait::Lost;
    }

    let timeout = tokio::time::sleep(context.config.heartbeat_timeout);
    tokio::pin!(timeout);
    let mut shutdown = context.shutdown.clone();
    loop {
        tokio::select! {
            _ = shutdown.changed() => return HeartbeatWait::Shutdown,
            _ = timeout.as_mut() => return HeartbeatWait::Lost,
            result = connection.recv() => match result {
                Ok(Message::HeartbeatAck { .. }) => return HeartbeatWait::Acked,
                Ok(Message::Goodbye { .. }) => return HeartbeatWait::Lost,
                Ok(_) => {}
                Err(_) => return HeartbeatWait::Lost,
            },
            command = commands.recv() => match command {
                None => return HeartbeatWait::Shutdown,
                Some(DeviceCommand::Disconnect) => return HeartbeatWait::Disconnect,
                Some(DeviceCommand::Forget) => {
                    return HeartbeatWait::Forget;
                }
                Some(DeviceCommand::Pair) => return HeartbeatWait::Repair,
                Some(_) => {}
            }
        }
    }
}

/// A local bind address for controller client endpoints.
fn local_bind(remote: SocketAddr) -> SocketAddr {
    if remote.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    }
    .parse()
    .expect("literal address")
}

/// Generates a unique pairing request identifier.
fn generate_request_id() -> String {
    use rand::Rng as _;
    let mut bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "req-{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}
