//! Foreground, one-use desktop sessions with mutual out-of-band public key pinning.
mod adaptive;
mod audio;
mod audio_codec;
mod bandwidth;
pub mod catalog;
pub use audio::inputs as audio_inputs;
pub use audio::outputs as audio_outputs;
pub use audio::{Options as AudioOptions, Quality as AudioQuality};
pub use bandwidth::{BandwidthBudget, VideoProfile};
mod clipboard_approval;
mod exchange;
mod flow;
mod gamepad;
mod input;
mod keyboard_layout;
#[cfg(test)]
mod lan_test;
mod layout;
#[cfg(all(test, target_os = "linux"))]
mod layout_test;
pub mod libraries;
mod resumable;
#[cfg(windows)]
mod session_timer;
#[cfg(test)]
mod tests;
mod video;
mod wire;

pub use flow::{Flow, FlowHandle};
pub use keyboard_layout::KeyboardMapping;

/// Maximum number of regular files accepted in one local selection.
pub const MAX_FILE_SELECTION: usize = 16;

use relay_identity::{DataRole, DeviceIdentity, default_data_dir};
use relay_media::Display;
use relay_pairing::TrustStore;
use serde::{Deserialize, Serialize};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};
use wire::{Pair, recv, send};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const SECOND: Duration = Duration::from_secs(1);
// Version 8 adds decoder capabilities and a codec identifier on video frames.
const DESKTOP_PROTOCOL_VERSION: u16 = 8;
// Version 9 adds explicit gamepad consent and control messages.
const GAMEPAD_PROTOCOL_VERSION: u16 = 9;

/// A lost input lease or stalled video requires releasing input before reconnecting.
#[derive(Debug, thiserror::Error)]
#[error("Connection interrupted. Local input restored.")]
struct Interrupted;

/// A changed display requires fresh geometry and released input before reconnecting.
#[derive(Debug, thiserror::Error)]
#[error("Display layout changed. Local input restored.")]
struct DisplayChanged;

/// Local input failures, especially emergency release, must never reconnect.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct InputStopped(String);

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub host: bool,
    /// Keep listening for this exact paired controller until the host stops sharing.
    #[serde(default)]
    pub keep_available: bool,
    pub address: SocketAddr,
    pub peer: String,
    pub display: String,
    pub control: bool,
    #[serde(default)]
    pub gamepad: bool,
    pub clipboard: bool,
    pub files: bool,
    #[serde(default)]
    pub clipboard_files: bool,
    #[serde(default)]
    pub audio: bool,
    #[serde(default)]
    pub microphone: bool,
    #[serde(default)]
    pub audio_options: audio::Options,
    #[serde(default)]
    pub video_profile: VideoProfile,
    #[serde(default)]
    pub windowed: bool,
    /// Controller-side letter-position mapping. Physical keys are the default.
    #[serde(default)]
    pub keyboard_mapping: KeyboardMapping,
    /// Optional self-hosted internet path. Direct connections are still tried first.
    #[serde(default)]
    pub internet: Option<relay_connectivity::InternetConfig>,
}
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: String,
    pub detail: String,
    pub transfer: String,
    pub fingerprint: String,
    pub control: bool,
    #[serde(default)]
    pub gamepad: bool,
    pub clipboard: bool,
    pub files: bool,
    pub clipboard_files: bool,
    pub audio: bool,
    pub microphone: bool,
    pub frames: u64,
    pub video_fps: Option<u32>,
    pub capture_target_fps: Option<u32>,
    pub encode_ms: Option<f64>,
    pub decode_ms: Option<f64>,
    pub present_ms: Option<f64>,
    pub windowed: bool,
    pub host: bool,
    pub display: String,
    /// Local capture identity used to prevent duplicate assignments after a mode change.
    #[serde(skip)]
    pub display_id: String,
    /// Stable local monitor identity, never sent to the webview or peer.
    #[serde(skip)]
    pub display_key: Option<String>,
    pub peer: String,
    pub internet_ticket: Option<String>,
    pub path: Option<relay_connectivity::PathStats>,
    pub video_bitrate: Option<u32>,
    pub audio_bitrate: Option<u32>,
    pub audio_buffer_ms: Option<u64>,
    pub audio_playout_ms: Option<u64>,
    pub audio_error: Option<String>,
    pub microphone_bitrate: Option<u32>,
}
type Shared = Arc<Mutex<Status>>;
fn update(state: &Shared, f: impl FnOnce(&mut Status)) {
    f(&mut state.lock().unwrap_or_else(|p| p.into_inner()))
}
pub struct Desktop {
    identity: Option<DeviceIdentity>,
    persistent: Option<(DeviceIdentity, PathBuf)>,
    state: Shared,
    stop: Option<oneshot::Sender<()>>,
    outgoing: Option<mpsc::Sender<resumable::Intent>>,
    library: Option<mpsc::Sender<libraries::Command>>,
    bandwidth: BandwidthBudget,
}
impl Desktop {
    pub fn new() -> Result<Self> {
        let id = DeviceIdentity::generate()?;
        let state = Status {
            phase: "idle".into(),
            fingerprint: id.device_id().into(),
            ..Default::default()
        };
        Ok(Self {
            identity: Some(id),
            persistent: None,
            state: Arc::new(Mutex::new(state)),
            stop: None,
            outgoing: None,
            library: None,
            bandwidth: BandwidthBudget::default(),
        })
    }

    /// Use the same identity and trust store as the pairing service.
    pub fn paired(directory: PathBuf) -> Result<Self> {
        let id = DeviceIdentity::load_or_create(&directory)?;
        let state = Status {
            phase: "idle".into(),
            fingerprint: id.device_id().into(),
            ..Default::default()
        };
        Ok(Self {
            identity: Some(id.clone()),
            persistent: Some((id, directory)),
            state: Arc::new(Mutex::new(state)),
            stop: None,
            outgoing: None,
            library: None,
            bandwidth: BandwidthBudget::default(),
        })
    }

    /// Share a bandwidth budget with other sessions in this application.
    pub fn set_bandwidth_budget(&mut self, budget: BandwidthBudget) {
        self.bandwidth = budget;
    }

    /// Persistent desktop identity for the local controller or host.
    pub fn for_role(role: DataRole) -> Result<Self> {
        Self::paired(default_data_dir(role))
    }
    pub fn status(&mut self) -> Result<Status> {
        let mut state = self.state.lock().map_err(|_| "Session state unavailable")?;
        if self.identity.is_none() && matches!(state.phase.as_str(), "idle" | "error") {
            let id = match &self.persistent {
                Some((identity, _)) => identity.clone(),
                None => DeviceIdentity::generate()?,
            };
            state.fingerprint = id.device_id().into();
            self.identity = Some(id);
            self.stop = None;
            self.outgoing = None;
            self.library = None;
        }
        Ok(state.clone())
    }
    pub fn stop(&mut self) -> Result<()> {
        if let Some(tx) = self.stop.take() {
            // The worker may finish between the status poll and a disconnect.
            if tx.send(()).is_err() {
                tracing::debug!("Session worker already stopped");
            }
        }
        Ok(())
    }
    pub fn send_file(&mut self, path: PathBuf) -> Result<()> {
        self.send_files(vec![path])
    }

    /// Queue a selection as one bounded operation. File contents are prepared
    /// by the transfer worker after the selection has been accepted.
    pub fn send_files(&mut self, paths: Vec<PathBuf>) -> Result<()> {
        if paths.is_empty()
            || paths.len() > MAX_FILE_SELECTION
            || paths.iter().any(|p| !p.is_absolute())
        {
            return Err("Select up to 16 files using absolute paths".into());
        }
        let status = self.status()?;
        if status.phase != "connected" || !status.files {
            return Err("File exchange requires an authorized session".into());
        }
        self.outgoing
            .as_ref()
            .ok_or("Session ended")?
            .try_send(resumable::Intent {
                paths,
                clipboard: false,
            })?;
        Ok(())
    }
    pub fn library_request(
        &mut self,
        request: libraries::Request,
    ) -> Result<oneshot::Receiver<std::result::Result<libraries::Response, String>>> {
        let status = self.status()?;
        if status.phase != "connected" || !status.files || status.host {
            return Err("Browsing requires an authorized controller file session".into());
        }
        let (reply, result) = oneshot::channel();
        self.library
            .as_ref()
            .ok_or("Session ended")?
            .try_send(libraries::Command { request, reply })?;
        Ok(result)
    }

    pub fn start(&mut self, req: Request) -> Result<()> {
        self.start_inner(req, None)
    }

    /// Route controller input through the application-wide monitor flow.
    pub fn start_with_flow(&mut self, req: Request, flow: FlowHandle) -> Result<()> {
        if req.host {
            return Err("A host session cannot use controller input flow".into());
        }
        self.start_inner(req, Some(flow))
    }

    fn start_inner(&mut self, req: Request, flow: Option<FlowHandle>) -> Result<()> {
        req.audio_options.validate()?;
        if let Some(internet) = &req.internet {
            relay_connectivity::validate_relay_url(&internet.relay_url)?;
        }
        if req.audio && req.microphone {
            return Err(
                "Choose system audio or microphone forwarding to avoid an audio feedback loop"
                    .into(),
            );
        }
        let status = self.status()?;
        if req.windowed && (req.host || flow.is_some()) {
            return Err("Windowed viewing cannot use monitor routing or hosting".into());
        }
        if req.keep_available && !req.host {
            return Err("Only a host can allow repeat connections".into());
        }
        if req.peer.len() != 64
            || !req.peer.bytes().all(|b| b.is_ascii_hexdigit())
            || status.fingerprint == req.peer
            || req.address.port() == 0
            || (!req.host && req.address.ip().is_unspecified() && req.internet.is_none())
        {
            return Err(
                "Supply the other computer's full fingerprint and a valid IP address with port"
                    .into(),
            );
        }
        if let Some((_, directory)) = &self.persistent {
            let trust = TrustStore::open(TrustStore::in_directory(directory))?;
            if !trust.contains(&req.peer) {
                return Err("Pair this device in Devices before starting a desktop session".into());
            }
        }
        let displays = relay_media::enumerate_displays()?;
        let display = displays
            .iter()
            .find(|d| d.id.0 == req.display)
            .ok_or("Display disconnected")?
            .clone();
        if req.control
            && !req.host
            && !relay_input::platform::capabilities()
                .iter()
                .any(|c| c.suppression)
        {
            return Err(
                "This controller does not support safe input suppression. Choose view only.".into(),
            );
        }
        let (stop, rx) = oneshot::channel();
        let (outgoing, files) = mpsc::channel(64);
        let clipboard_outgoing = outgoing.clone();
        let (library, library_commands) = mpsc::channel(8);
        let id = self.identity.take().ok_or("A session is already running")?;
        let display_key = relay_media::display_persistence_key(&display).ok();
        let state = Arc::new(Mutex::new(Status {
            phase: "connecting".into(),
            detail: "Establishing authenticated connection".into(),
            fingerprint: status.fingerprint,
            host: req.host,
            peer: req.peer.clone(),
            display: display.name.clone(),
            display_id: display.id.0.clone(),
            display_key: display_key.clone(),
            ..Default::default()
        }));
        let shared = state.clone();
        let trust_directory = self.persistent.as_ref().map(|(_, dir)| dir.clone());
        let library_directory = trust_directory.clone();
        let bandwidth = self.bandwidth.clone();
        let trust_peer = req.peer.clone();
        let started = std::thread::Builder::new()
            .name("relay-session".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                        let runtime = tokio::runtime::Builder::new_multi_thread()
                            .worker_threads(2)
                            .enable_all()
                            .build()?;
                        runtime.block_on(async {
                            tokio::select! {
                                biased;
                                _=rx=>Ok(()),
                                result=watch_trust(trust_directory, &trust_peer)=>result,
                                result=run(id,req,display,displays,display_key,Workers {
                                    files, clipboard_outgoing, library: library_commands, flow,
                                    directory: library_directory,
                                    hosted: None,
                                    server: None,
                                    bandwidth,
                                },&shared)=>result
                            }
                        })
                    }))
                    .unwrap_or_else(|_| Err("Session worker stopped unexpectedly".into()));
                update(&shared, |s| {
                    s.phase = if result.is_err() { "error" } else { "idle" }.into();
                    s.detail = match result {
                        Ok(()) => "Session ended".into(),
                        Err(e) => e.to_string(),
                    };
                    s.control = false;
                    s.gamepad = false;
                    s.clipboard = false;
                    s.files = false;
                    s.clipboard_files = false;
                    s.audio = false;
                    s.microphone = false;
                });
            });
        if let Err(e) = started {
            self.identity = Some(match &self.persistent {
                Some((identity, _)) => identity.clone(),
                None => DeviceIdentity::generate()?,
            });
            update(&self.state, |s| {
                s.fingerprint = self.identity.as_ref().unwrap().device_id().into()
            });
            return Err(e.into());
        }
        self.state = state;
        self.stop = Some(stop);
        self.outgoing = Some(outgoing);
        self.library = Some(library);
        Ok(())
    }
}

async fn watch_trust(directory: Option<PathBuf>, peer: &str) -> Result<()> {
    let Some(directory) = directory else {
        return std::future::pending().await;
    };
    let store = TrustStore::open(TrustStore::in_directory(&directory))?;
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tick.tick().await;
        store.refresh()?;
        if !store.contains(peer) {
            return Err("Device trust was revoked. Session ended.".into());
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Offer {
    version: u16,
    host: bool,
    control: bool,
    clipboard: bool,
    files: bool,
    clipboard_files: bool,
    audio: bool,
    microphone: bool,
    audio_quality: audio::Quality,
    width: u32,
    height: u32,
    display: String,
    decode_codecs: u8,
}

// The nested struct is serialized inline by bincode. Version 8 stays byte-for-byte unchanged.
#[derive(Serialize, Deserialize)]
struct GamepadOffer {
    offer: Offer,
    gamepad: bool,
}

fn preflight_gamepad(
    version: u16,
    host_enabled: bool,
    peer_enabled: bool,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if version == GAMEPAD_PROTOCOL_VERSION && host_enabled && peer_enabled {
        check()?;
    }
    Ok(())
}

fn decode_offer(bytes: &[u8]) -> Result<(Offer, bool)> {
    use bincode::Options;
    let base: Offer = bincode::options()
        .with_limit(4096)
        .allow_trailing_bytes()
        .deserialize(bytes)?;
    match base.version {
        DESKTOP_PROTOCOL_VERSION => {
            let offer = bincode::options().with_limit(4096).deserialize(bytes)?;
            Ok((offer, false))
        }
        GAMEPAD_PROTOCOL_VERSION => {
            let extended: GamepadOffer = bincode::options().with_limit(4096).deserialize(bytes)?;
            Ok((extended.offer, extended.gamepad))
        }
        _ => Err("Incompatible desktop protocol. Update Relay on both computers.".into()),
    }
}

async fn send_offer(tx: &mut quinn::SendStream, offer: &Offer, gamepad: bool) -> Result<()> {
    if offer.version == GAMEPAD_PROTOCOL_VERSION {
        send(
            tx,
            &GamepadOffer {
                offer: offer.clone(),
                gamepad,
            },
            4096,
        )
        .await
    } else {
        send(tx, offer, 4096).await
    }
}

async fn receive_offer(rx: &mut quinn::RecvStream) -> Result<(Offer, bool)> {
    let bytes = tokio::time::timeout(5 * SECOND, wire::recv_bytes(rx, 4096))
        .await?
        .map_err(|error| {
            format!(
                "Invalid or incompatible desktop offer. Update Relay on both computers. {error}"
            )
        })?;
    decode_offer(&bytes)
}

fn validate_peer_offer(peer: &Offer, host: bool) -> Result<()> {
    if peer.host == host
        || !matches!(
            peer.version,
            DESKTOP_PROTOCOL_VERSION | GAMEPAD_PROTOCOL_VERSION
        )
    {
        return Err("Incompatible desktop protocol. Update Relay on both computers.".into());
    }
    if peer.decode_codecs & 1 == 0 || peer.decode_codecs & !7 != 0 {
        return Err("Invalid desktop codec capabilities".into());
    }
    Ok(())
}

struct Workers {
    files: mpsc::Receiver<resumable::Intent>,
    clipboard_outgoing: mpsc::Sender<resumable::Intent>,
    library: mpsc::Receiver<libraries::Command>,
    flow: Option<FlowHandle>,
    directory: Option<PathBuf>,
    hosted: Option<Arc<relay_connectivity::Hosted>>,
    server: Option<Arc<relay_transport::AgentServer>>,
    bandwidth: BandwidthBudget,
}

enum SessionEnd {
    Stopped,
    Interrupted,
    ConnectFailed(String),
}

/// Closing explicitly on cancellation distinguishes a user stop from a lost link.
struct SessionGuard(quinn::Connection);

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.0.close(0u32.into(), b"Session ended");
    }
}

fn retryable(
    reason: Option<&quinn::ConnectionError>,
    error: &(dyn std::error::Error + 'static),
) -> bool {
    if error.is::<InputStopped>() {
        return false;
    }
    match reason {
        Some(quinn::ConnectionError::TimedOut | quinn::ConnectionError::Reset) => true,
        Some(quinn::ConnectionError::ApplicationClosed(close)) => close.error_code == 2u32.into(),
        Some(_) => false,
        None => error.is::<Interrupted>() || error.is::<DisplayChanged>(),
    }
}

async fn run(
    id: DeviceIdentity,
    req: Request,
    mut display: Display,
    mut displays: Vec<Display>,
    display_key: Option<String>,
    mut workers: Workers,
    state: &Shared,
) -> Result<()> {
    let original = display.clone();
    let mut refresh_layout = false;
    let mut deadline = None;
    let mut delay = Duration::from_millis(250);
    let mut last_error = None;
    loop {
        let started = Instant::now();
        let remaining = deadline.map(|end: Instant| end.saturating_duration_since(Instant::now()));
        if remaining.is_some_and(|time| time.is_zero()) {
            return Err(format!(
                "Reconnect timed out. Start a new session to try again. Last error: {}",
                last_error.as_deref().unwrap_or("connection interrupted")
            )
            .into());
        }
        if refresh_layout {
            let current = tokio::task::spawn_blocking(relay_media::enumerate_displays).await?;
            let resolved = current
                .as_ref()
                .map_err(|e| (e.to_string(), false))
                .and_then(|current| {
                    layout::resolve_with(&original, display_key.as_deref(), current, |display| {
                        relay_media::display_persistence_key(display).ok()
                    })
                    .map_err(|e| {
                        let requires_selection = matches!(
                            e,
                            layout::ResolveError::Ambiguous | layout::ResolveError::Unstable
                        );
                        (e.to_string(), requires_selection)
                    })
                });
            match (current, resolved) {
                (Ok(current), Ok(selected)) => {
                    update(state, |s| {
                        s.display_id = selected.id.0.clone();
                        s.display = selected.name.clone();
                    });
                    display = selected;
                    displays = current;
                }
                (_, Err((message, true))) => {
                    return Err(message.into());
                }
                (_, Err((message, false)))
                    if deadline.is_some() || (req.host && req.keep_available) =>
                {
                    last_error = Some(message.clone());
                    update(state, |s| {
                        s.phase = "connecting".into();
                        s.detail = format!("{message}. Local input restored. Waiting.");
                    });
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(4 * SECOND);
                    continue;
                }
                (_, Err((message, _))) => return Err(message.into()),
                (Err(error), Ok(_)) => return Err(error.into()),
            }
        }
        refresh_layout = true;
        match run_once(
            &id,
            &req,
            &display,
            &displays,
            display_key.as_deref(),
            &mut workers,
            state,
            remaining,
        )
        .await?
        {
            SessionEnd::Stopped if req.host && req.keep_available => {
                deadline = None;
                delay = Duration::from_millis(250);
                update(state, |s| {
                    s.phase = "connecting".into();
                    s.detail =
                        "Ready for the approved controller · repeat connections enabled".into();
                    s.control = false;
                    s.gamepad = false;
                    s.clipboard = false;
                    s.clipboard_files = false;
                    s.files = false;
                    s.audio = false;
                    s.microphone = false;
                });
            }
            SessionEnd::Stopped => return Ok(()),
            SessionEnd::Interrupted if req.host && req.keep_available => {
                deadline = None;
                delay = Duration::from_millis(250);
                update(state, |s| {
                    s.phase = "connecting".into();
                    s.detail = "Waiting for the approved controller to reconnect".into();
                    s.control = false;
                    s.gamepad = false;
                    s.clipboard = false;
                    s.clipboard_files = false;
                    s.files = false;
                    s.audio = false;
                    s.microphone = false;
                });
            }
            SessionEnd::ConnectFailed(message) if deadline.is_none() => return Err(message.into()),
            SessionEnd::ConnectFailed(message) => last_error = Some(message),
            SessionEnd::Interrupted => {
                if deadline.is_none() || started.elapsed() > 10 * SECOND {
                    deadline = Some(Instant::now() + 60 * SECOND);
                    delay = Duration::from_millis(250);
                }
            }
        }
        // A preauthorized host re-arms without starting the reconnect deadline.
        if req.host && req.keep_available && deadline.is_none() {
            while workers.files.try_recv().is_ok() {}
            while let Ok(command) = workers.library.try_recv() {
                let _ = command
                    .reply
                    .send(Err("Session ended. Try again after reconnecting.".into()));
            }
            continue;
        }
        // Never replay an interrupted transfer or a request made for the old connection.
        while workers.files.try_recv().is_ok() {}
        while let Ok(command) = workers.library.try_recv() {
            let _ = command.reply.send(Err(
                "Connection interrupted. Try again after reconnecting.".into(),
            ));
        }
        update(state, |s| {
            s.phase = "connecting".into();
            s.detail = "Connection interrupted · local input restored · reconnecting".into();
            s.control = false;
            s.gamepad = false;
            s.clipboard = false;
            s.clipboard_files = false;
            s.files = false;
            s.audio = false;
            s.microphone = false;
        });
        let remaining = deadline
            .expect("reconnect deadline")
            .saturating_duration_since(Instant::now());
        tokio::time::sleep(delay.min(remaining)).await;
        delay = (delay * 2).min(4 * SECOND);
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_once(
    id: &DeviceIdentity,
    req: &Request,
    display: &Display,
    displays: &[Display],
    display_key: Option<&str>,
    workers: &mut Workers,
    state: &Shared,
    reconnect_remaining: Option<Duration>,
) -> Result<SessionEnd> {
    let host = req.host;
    let connect_timeout = if host {
        120 * SECOND
    } else if req.internet.is_some() {
        55 * SECOND
    } else {
        15 * SECOND
    };
    let connect_timeout = reconnect_remaining.map_or(connect_timeout, |left| {
        connect_timeout
            .min(left)
            .min(if host { 15 * SECOND } else { 5 * SECOND })
    });
    // Persistent sessions require the exact certificate approved during pairing.
    // One-use CLI sessions rely on the fingerprint explicitly exchanged locally.
    let pinned_cert = if let Some(directory) = &workers.directory {
        let trust = TrustStore::open(TrustStore::in_directory(directory))?;
        let device = trust.get(&req.peer).ok_or("Device trust was revoked")?;
        Some(relay_identity::cert_der_from_pem(&device.tls_cert_pem)?)
    } else {
        None
    };
    let connecting = wire::connect_with_internet(
        id,
        &req.peer,
        req.address,
        host,
        pinned_cert.as_deref(),
        req.internet.as_ref(),
        workers.directory.as_deref(),
        workers.hosted.clone(),
        workers.server.clone(),
        |addr, ticket| {
            update(state, |s| {
                s.detail = format!("Waiting for the approved controller on {addr}");
                s.internet_ticket = ticket;
            })
        },
    );
    let connection = if host && req.keep_available {
        Ok(connecting.await)
    } else {
        tokio::time::timeout(connect_timeout, connecting).await
    };
    let mut channels = match connection {
        Ok(Ok(channels)) => channels,
        Ok(Err(error))
            if error.is::<wire::PeerMismatch>()
                || error
                    .downcast_ref::<relay_transport::TransportError>()
                    .is_some_and(|e| e.is_identity_change()) =>
        {
            return Err(error);
        }
        Ok(Err(error)) => return Ok(SessionEnd::ConnectFailed(error.to_string())),
        Err(_) => {
            return Ok(SessionEnd::ConnectFailed(
                "Connection timed out. Check the IP, port and fingerprints.".into(),
            ));
        }
    };
    let _guard = SessionGuard(channels.connection.clone());
    if let Some(server) = &channels.server {
        workers.server = Some(Arc::clone(server));
    }
    if let Some(wire::Network::Hosted(hosted)) = &channels.network {
        workers.hosted = Some(Arc::clone(hosted));
    }
    let network = channels.network.take();
    let decode_codecs = if host {
        1
    } else {
        tokio::task::spawn_blocking(relay_media::decoder_codecs).await??
    };
    let mut hello = Offer {
        version: if req.gamepad && !host {
            GAMEPAD_PROTOCOL_VERSION
        } else {
            DESKTOP_PROTOCOL_VERSION
        },
        host,
        control: req.control,
        clipboard: req.clipboard,
        files: req.files,
        clipboard_files: req.clipboard && req.files && req.clipboard_files,
        audio: req.audio,
        microphone: req.microphone,
        audio_quality: req.audio_options.quality,
        width: display.size.width,
        height: display.size.height,
        display: display.id.0.clone(),
        decode_codecs,
    };
    // The operating-system clipboard is shared by all screens. Only one
    // connection may synchronize it at a time, including during a screen switch.
    let mut _clipboard_lease = None;
    let (peer, peer_gamepad) = if host {
        // The controller chooses the version. Legacy controllers already send
        // their version-8 offer before waiting for a response.
        let (peer, gamepad) = receive_offer(&mut channels.control.1).await?;
        validate_peer_offer(&peer, host)?;
        if req.clipboard && peer.clipboard {
            static CLIPBOARD: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
                std::sync::OnceLock::new();
            let semaphore = CLIPBOARD
                .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)))
                .clone();
            _clipboard_lease =
                tokio::time::timeout(std::time::Duration::from_secs(2), semaphore.acquire_owned())
                    .await
                    .ok()
                    .and_then(|lease| lease.ok());
            hello.clipboard = _clipboard_lease.is_some();
            hello.clipboard_files = hello.clipboard && req.files && req.clipboard_files;
        }
        hello.version = peer.version;
        preflight_gamepad(hello.version, req.gamepad, gamepad, || {
            Ok(relay_input::GamepadOutput::check_available()?)
        })?;
        send_offer(&mut channels.control.0, &hello, req.gamepad).await?;
        (peer, gamepad)
    } else {
        send_offer(&mut channels.control.0, &hello, req.gamepad).await?;
        let (peer, gamepad) = receive_offer(&mut channels.control.1).await?;
        validate_peer_offer(&peer, host)?;
        if peer.version != hello.version {
            return Err("Incompatible desktop protocol. Update Relay on both computers.".into());
        }
        if req.gamepad && !gamepad {
            return Err("Gamepad forwarding requires approval on both computers.".into());
        }
        (peer, gamepad)
    };
    let gamepad = hello.version == GAMEPAD_PROTOCOL_VERSION && req.gamepad && peer_gamepad;
    let control = req.control && peer.control;
    let clip = hello.clipboard && peer.clipboard;
    let exchange = req.files && peer.files;
    let clipboard_files = clip && exchange && req.clipboard_files && peer.clipboard_files;
    let audio = req.audio && peer.audio;
    let microphone = req.microphone && peer.microphone;
    let audio_quality = req.audio_options.quality.min(peer.audio_quality);
    let source = if host { &hello } else { &peer };
    let size = relay_media::Size::new(source.width, source.height)?;
    let (active, ready) = tokio::sync::watch::channel(false);
    let (video_clock, video_time) = tokio::sync::watch::channel(None);
    let session_start = Instant::now();
    update(state, |s| {
        s.phase = "connected".into();
        s.detail = "Authenticated · waiting for video".into();
        s.capture_target_fps = None;
        s.encode_ms = None;
        s.decode_ms = None;
        s.present_ms = None;
        s.control = control;
        s.windowed = req.windowed;
        s.gamepad = gamepad;
        s.clipboard = clip;
        s.files = exchange;
        s.clipboard_files = clipboard_files;
        s.audio = audio;
        s.microphone = microphone;
    });
    #[cfg(windows)]
    let _timer = session_timer::SessionTimer::request();
    let (window_tx, window_rx) = mpsc::channel(256);
    let video = async {
        if host {
            video::publish(
                channels.video.0,
                video::Publish {
                    display,
                    state,
                    network: network.as_ref(),
                    start: session_start,
                    supported: peer.decode_codecs,
                    profile: req.video_profile,
                    budget: &workers.bandwidth,
                    connection: &channels.connection,
                },
            )
            .await
        } else {
            video::view(
                channels.video.1,
                display,
                size,
                active,
                state,
                Some(video_clock),
                video::Viewer {
                    supported: decode_codecs,
                    windowed: req.windowed,
                    input: (req.windowed && control).then_some(window_tx),
                },
            )
            .await
        }
    };
    // A changed layout invalidates both capture dimensions and input routing.
    // End this transport first so every input lease is released before a new
    // offer and routing map are built on the next authenticated connection.
    let layout_watch = async {
        let mut tick = tokio::time::interval(SECOND);
        loop {
            tick.tick().await;
            let current = tokio::task::spawn_blocking(relay_media::enumerate_displays).await;
            let unchanged = current
                .ok()
                .and_then(|result| result.ok())
                .is_some_and(|current| {
                    layout::same_layout(displays, &current)
                        && layout::still_selected(display, display_key, &current)
                });
            if !unchanged {
                return Err::<(), Box<dyn std::error::Error + Send + Sync>>(DisplayChanged.into());
            }
        }
    };
    let capture_failed = std::sync::atomic::AtomicBool::new(false);
    let result = tokio::select! {
        biased;
        // A local emergency stop takes precedence over a simultaneous layout change.
        r=input::drive(channels.control,input::Context {
            local:display, displays:displays.to_vec(), source, req, enabled:control, gamepad, ready, flow:workers.flow.clone(),window_rx,
        }, &capture_failed)=>r,
        r=layout_watch=>r,
        _=async {
            let mut tick = tokio::time::interval(SECOND);
            loop {
                tick.tick().await;
                let path = network.as_ref().map(wire::Network::stats).unwrap_or_else(|| relay_connectivity::PathStats {
                    kind: "direct".into(),
                    rtt_ms: Some(channels.connection.rtt().as_millis() as u64),
                    ..Default::default()
                });
                update(state, |s| s.path = Some(path));
            }
        } => unreachable!(),
        r=video=>r,
        r=exchange::clipboard(channels.clipboard,clip,clipboard_files,workers.clipboard_outgoing.clone(),id.device_id(),&req.peer,state)=>r,
        r=resumable::drive(channels.files,channels.receipts,&mut workers.files,resumable::Session {
            enabled: exchange, clipboard_files, me: id.device_id(), peer: &req.peer, state,
        })=>r,
        r=audio::stream(channels.audio,host,audio,&req.audio_options,audio_quality,session_start,video_time,state)=>r,
        r=audio::microphone(channels.microphone,host,microphone,&req.audio_options,audio_quality,session_start,state)=>r,
        r=libraries::drive(channels.library,exchange,&mut workers.library,libraries::Service {
            host, directory:workers.directory.clone(), me:id.device_id(), peer:&req.peer, state,
        })=>r,
    };
    // Native capture, presentation or injection can fail before the periodic
    // layout check observes a mode change. Retry only when the layout changed.
    let flow_stopped =
        !host && control && workers.flow.as_ref().is_some_and(FlowHandle::is_stopped);
    let result = if capture_failed.load(std::sync::atomic::Ordering::Acquire) || flow_stopped {
        Err(InputStopped("Local input stopped. Session ended.".into()).into())
    } else {
        result
    };
    let result = match result {
        Err(error)
            if (error.is::<relay_media::MediaError>()
                || error.is::<relay_render::RenderError>()
                || error.is::<relay_input::InputError>())
                && !layout::unchanged_now(displays, display, display_key) =>
        {
            Err(DisplayChanged.into())
        }
        other => other,
    };
    let reason = channels.connection.close_reason();
    let input_stopped = result
        .as_ref()
        .err()
        .is_some_and(|error| error.is::<InputStopped>());
    let peer_ended = !input_stopped
        && matches!(
            reason,
            Some(quinn::ConnectionError::ApplicationClosed(ref close)) if close.error_code == 0u32.into()
        );
    let interrupted = result
        .as_ref()
        .err()
        .is_some_and(|error| retryable(reason.as_ref(), error.as_ref()));
    let failed = result.is_err() && !peer_ended && !interrupted;
    channels.connection.close(
        (if interrupted {
            2u32
        } else if failed {
            1u32
        } else {
            0u32
        })
        .into(),
        if interrupted {
            b"Connection interrupted"
        } else if failed {
            b"Session failed"
        } else {
            b"Session ended"
        },
    );
    if peer_ended {
        Ok(SessionEnd::Stopped)
    } else if interrupted {
        Ok(SessionEnd::Interrupted)
    } else {
        result.map(|_| SessionEnd::Stopped)
    }
}
