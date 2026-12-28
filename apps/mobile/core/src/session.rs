//! Foreground-only remote sessions. Queues are bounded and trust is rechecked.
use crate::{
    controller::{Controller, Route},
    files::{self, LibraryRequest},
    wire::{self, Control, InputEvent, InputKind, Offer, Quality, Result},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use relay_clipboard::{
    Activation, Config, Direction, Format, Peer, Representation, Snapshot, SyncEngine, Update,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

const CLIP: u64 = 4 * 1024 * 1024;

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    pub control: bool,
    pub clipboard: bool,
    pub files: bool,
    pub audio: bool,
}

#[derive(Default)]
struct State {
    connected: bool,
    width: u32,
    height: u32,
    options: Options,
    frames: VecDeque<Vec<u8>>,
    awaiting_keyframe: bool,
    audio: VecDeque<Vec<u8>>,
    events: VecDeque<Value>,
    detail: String,
}

type Shared = Arc<Mutex<State>>;
fn event(state: &Shared, value: Value) {
    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
    if s.events.len() >= 16 {
        s.events.pop_front();
    }
    s.events.push_back(value);
}

enum InputCommand {
    Event(InputKind),
    Release,
}

pub struct Session {
    id: Uuid,
    state: Shared,
    stop: watch::Sender<bool>,
    input: mpsc::Sender<InputCommand>,
    clipboard: mpsc::Sender<Snapshot>,
    uploads: mpsc::Sender<files::StagedFile>,
    outbox: PathBuf,
    libraries: mpsc::Sender<LibraryRequest>,
}

impl Session {
    pub async fn start(
        controller: Arc<Controller>,
        peer: String,
        route: Option<Route>,
        options: Options,
        directory: PathBuf,
    ) -> Result<Self> {
        std::fs::create_dir_all(directory.join("inbox"))?;
        std::fs::create_dir_all(directory.join("outbox"))?;
        let (connection, tunnel) = controller.trusted(&peer, route).await?;
        let trusted_cert = connection.peer_cert_der().to_vec();
        let (connection, mut tx, mut rx, client) = connection.into_streams();
        tx.set_priority(3)?;
        let video = wire::channel(&connection, 1).await?;
        let clip = wire::channel(&connection, 2).await?;
        let files = wire::channel(&connection, 3).await?;
        let audio = wire::channel(&connection, 4).await?;
        let library = wire::channel(&connection, 5).await?;
        let receipts = wire::channel(&connection, 6).await?;
        let microphone = wire::channel(&connection, 7).await?;
        controller.verify_trust(&peer, &trusted_cert)?;
        let offer = Offer {
            version: wire::VERSION,
            host: false,
            control: options.control,
            clipboard: options.clipboard,
            files: options.files,
            clipboard_files: false,
            audio: options.audio,
            microphone: false,
            audio_quality: Quality::Low,
            width: 0,
            height: 0,
            display: "mobile".into(),
            decode_codecs: wire::H264_CAP,
        };
        wire::send(&mut tx, &offer, 4096).await?;
        let remote: Offer =
            tokio::time::timeout(Duration::from_secs(8), wire::recv(&mut rx, 4096)).await??;
        if !remote.host
            || remote.version != wire::VERSION
            || remote.decode_codecs & 1 == 0
            || remote.decode_codecs & !7 != 0
            || remote.width == 0
            || remote.height == 0
            || remote.width > 16384
            || remote.height > 16384
        {
            connection.close(1u32.into(), b"Incompatible desktop");
            return Err("Incompatible desktop session".into());
        }
        controller.verify_trust(&peer, &trusted_cert)?;
        let negotiated = Options {
            control: options.control && remote.control,
            clipboard: options.clipboard && remote.clipboard,
            files: options.files && remote.files,
            audio: options.audio && remote.audio,
        };
        let state = Arc::new(Mutex::new(State {
            connected: true,
            width: remote.width,
            height: remote.height,
            options: negotiated.clone(),
            awaiting_keyframe: true,
            detail: format!("Connected · {} × {}", remote.width, remote.height),
            ..Default::default()
        }));
        let (stop, mut stopped) = watch::channel(false);
        let (input, input_rx) = mpsc::channel::<InputCommand>(128);
        let (clipboard, clip_rx) = mpsc::channel(4);
        let (uploads, upload_rx) = mpsc::channel(4);
        let (libraries, library_rx) = mpsc::channel(4);
        let control_enabled = negotiated.control;
        let files_enabled = negotiated.files;
        let audio_enabled = negotiated.audio;
        let inbox = directory.join("inbox");
        let outbox = directory.join("outbox");
        let staged_root = outbox.clone();
        let trusted_peer = peer.clone();
        let shared = state.clone();
        let conn = connection.clone();
        tokio::spawn(async move {
            let _retained = (client, tunnel, microphone);
            let video_state = shared.clone();
            let video_work = async move {
                let (_, mut rx) = video;
                loop {
                    let frame = wire::frame(&mut rx).await?;
                    let key = frame[8] != 0;
                    let mut state = video_state
                        .lock()
                        .map_err(|_| "Session state unavailable")?;
                    if state.frames.len() >= 4 {
                        state.frames.clear();
                        state.awaiting_keyframe = true;
                    }
                    if key {
                        state.awaiting_keyframe = false;
                    }
                    if !state.awaiting_keyframe {
                        state.frames.push_back(frame);
                    }
                }
                #[allow(unreachable_code)]
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            };
            let control_work = async move {
                let read = async {
                    loop {
                        match wire::recv::<Control>(&mut rx, 256).await? {
                            Control::Pulse => {}
                            _ => return Err::<(), _>("Unexpected host control message".into()),
                        }
                    }
                };
                let write = async {
                    let mut input_rx = input_rx;
                    let start = Instant::now();
                    let mut sequence = 0u64;
                    let mut pulse = tokio::time::interval(Duration::from_millis(250));
                    loop {
                        tokio::select! {
                            _ = pulse.tick() => wire::send(&mut tx, &Control::Pulse, 256).await?,
                            kind = input_rx.recv() => {
                                let command = kind.ok_or("Input closed")?;
                                if control_enabled {
                                    match command {
                                        InputCommand::Release => wire::send(&mut tx, &Control::Release, 256).await?,
                                        InputCommand::Event(kind) if kind.valid() => {
                                            sequence += 1;
                                            let timestamp_us = start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
                                            wire::send(&mut tx, &Control::Event(InputEvent { sequence, timestamp_us, kind }), 256).await?;
                                        }
                                        _ => return Err("Invalid input".into()),
                                    }
                                }
                            }
                        }
                    }
                    #[allow(unreachable_code)]
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                };
                tokio::select! { result = read => result, result = write => result }
            };
            let clip_work = clipboard_work(
                clip,
                clip_rx,
                controller.identity.device_id().into(),
                peer.clone(),
                shared.clone(),
            );
            let file_peer = peer.clone();
            let file_state = shared.clone();
            let upload_state = shared.clone();
            let lib_state = shared.clone();
            let me = controller.identity.device_id().to_owned();
            let inbound = async move {
                if !files_enabled {
                    return std::future::pending().await;
                }
                files::receive_files(files.1, receipts.0, inbox, file_peer, move |path| {
                    event(&file_state, json!({"kind":"receivedFile","path":path}))
                })
                .await
            };
            // These streams have independent directions for simultaneous transfers.
            let upload_peer = peer.clone();
            let upload_directory = outbox;
            let outbound = async move {
                if !files_enabled {
                    return std::future::pending().await;
                }
                files::upload_files(
                    files.0,
                    receipts.1,
                    upload_rx,
                    upload_directory,
                    me,
                    upload_peer,
                    move |message| {
                        event(&upload_state, json!({"kind":"transfer","message":message}))
                    },
                )
                .await
            };
            let lib = async move {
                if !files_enabled {
                    return std::future::pending().await;
                }
                files::libraries(
                    library.0,
                    library.1,
                    library_rx,
                    directory.join("inbox"),
                    peer,
                    move |value| event(&lib_state, value),
                )
                .await
            };
            let audio_state = shared.clone();
            let audio_work = async move {
                if !audio_enabled {
                    return std::future::pending().await;
                }
                audio_work(audio.1, audio_state).await
            };
            let trust_work = async {
                let mut tick = tokio::time::interval(Duration::from_secs(2));
                loop {
                    tick.tick().await;
                    controller.verify_trust(&trusted_peer, &trusted_cert)?;
                }
                #[allow(unreachable_code)]
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            };
            let result: Result<()> = tokio::select! {
                _ = stopped.changed() => Ok(()),
                result = trust_work => result,
                result = video_work => result,
                result = control_work => result,
                result = clip_work => result,
                result = inbound => result,
                result = outbound => result,
                result = lib => result,
                result = audio_work => result,
            };
            conn.close(0u32.into(), b"Mobile session ended");
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            s.connected = false;
            s.frames.clear();
            s.audio.clear();
            s.detail = match result {
                Ok(()) => "Disconnected".into(),
                Err(e) => format!("Session ended: {e}"),
            };
        });
        Ok(Self {
            id: Uuid::new_v4(),
            state,
            stop,
            input,
            clipboard,
            uploads,
            outbox: staged_root,
            libraries,
        })
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    /// Reject commands queued for a previous connection.
    pub fn check_id(&self, id: Uuid) -> Result<()> {
        if self.id != id {
            return Err("The remote session changed".into());
        }
        Ok(())
    }

    pub fn stop(&self) {
        self.stop.send_replace(true);
    }
    pub fn status(&self) -> Value {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        json!({"connected":s.connected,"width":s.width,"height":s.height,"detail":s.detail,"control":s.options.control,
            "clipboard":s.options.clipboard,"files":s.options.files,"audio":s.options.audio})
    }
    pub fn frame(&self) -> Option<Vec<u8>> {
        self.state.lock().ok()?.frames.pop_front()
    }
    pub fn audio(&self) -> Option<Vec<u8>> {
        self.state.lock().ok()?.audio.pop_front()
    }
    pub fn next_event(&self) -> Option<Value> {
        self.state.lock().ok()?.events.pop_front()
    }
    fn permits(&self, check: impl FnOnce(&Options) -> bool) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| s.connected && check(&s.options))
    }

    pub fn input(&self, input: InputKind) -> Result<()> {
        if !input.valid() || !self.permits(|options| options.control) {
            return Err("Input is not authorized".into());
        }
        if self.input.try_send(InputCommand::Event(input)).is_err() {
            self.stop();
            return Err("Input queue stopped; session closed for safety".into());
        }
        Ok(())
    }
    pub fn release_input(&self) -> Result<()> {
        if self.input.try_send(InputCommand::Release).is_err() {
            self.stop();
            return Err("Input queue stopped; session closed for safety".into());
        }
        Ok(())
    }
    pub fn clipboard(&self, snapshot: Snapshot) -> Result<()> {
        if !self.permits(|options| options.clipboard) {
            return Err("Clipboard is not authorized".into());
        }
        self.clipboard
            .try_send(snapshot)
            .map_err(|_| "Clipboard queue unavailable".into())
    }
    pub fn upload(&self, name: String) -> Result<()> {
        if !self.permits(|options| options.files) {
            return Err("Files are not authorized".into());
        }
        let staged = files::StagedFile::new(&self.outbox, name)?;
        self.uploads
            .try_send(staged)
            .map_err(|_| "File queue unavailable".into())
    }
    pub fn library(&self, request: LibraryRequest) -> Result<()> {
        if !self.permits(|options| options.files) {
            return Err("Files are not authorized".into());
        }
        self.libraries
            .try_send(request)
            .map_err(|_| "Library queue unavailable".into())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn clipboard_work(
    (mut tx, mut rx): (quinn::SendStream, quinn::RecvStream),
    mut commands: mpsc::Receiver<Snapshot>,
    me: String,
    peer: String,
    state: Shared,
) -> Result<()> {
    let enabled = state
        .lock()
        .map_err(|_| "Session unavailable")?
        .options
        .clipboard;
    if !enabled {
        return std::future::pending().await;
    }
    let mut engine = SyncEngine::new(
        me,
        Config {
            direction: Direction::Both,
            formats: vec![Format::Text, Format::Image],
            max_bytes: CLIP as usize,
            compression: true,
        },
    )?;
    engine.set_peer(
        peer.clone(),
        Peer::from_capabilities(Direction::Both, engine.capabilities()),
    )?;
    engine.activate(Activation::RemoteSession)?;
    let engine = Arc::new(Mutex::new(engine));
    let receiving = engine.clone();
    let read = async move {
        loop {
            let update: Update = wire::recv(&mut rx, CLIP + 4096).await?;
            let snapshot = receiving
                .lock()
                .map_err(|_| "Clipboard unavailable")?
                .receive(&peer, &update)?;
            if let Some(snapshot) = snapshot {
                for rep in snapshot.representations {
                    match rep {
                        Representation::Text(text) => {
                            event(&state, json!({"kind":"clipboardText","text":text}))
                        }
                        Representation::Image {
                            width,
                            height,
                            rgba,
                        } => event(
                            &state,
                            json!({"kind":"clipboardImage","width":width,"height":height,"rgba":STANDARD.encode(rgba)}),
                        ),
                        _ => {}
                    }
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let write = async move {
        while let Some(snapshot) = commands.recv().await {
            let updates = engine
                .lock()
                .map_err(|_| "Clipboard unavailable")?
                .local_change(&snapshot)?;
            for (_, update) in updates {
                wire::send(&mut tx, &update, CLIP + 4096).await?;
            }
        }
        Err("Clipboard stopped".into())
    };
    tokio::select! { result = read => result, result = write => result }
}

async fn audio_work(mut rx: quinn::RecvStream, state: Shared) -> Result<()> {
    let mut decoder = opus::Decoder::new(48000, opus::Channels::Stereo)?;
    let mut previous: Option<(u64, u64)> = None;
    loop {
        let mut header = [0; 18];
        rx.read_exact(&mut header).await?;
        let sequence = u64::from_be_bytes(header[..8].try_into()?);
        let timestamp = u64::from_be_bytes(header[8..16].try_into()?);
        let length = u16::from_be_bytes(header[16..].try_into()?) as usize;
        if length == 0
            || length > 1275
            || previous.is_some_and(|(s, t)| sequence <= s || timestamp <= t)
        {
            return Err("Invalid audio packet".into());
        }
        previous = Some((sequence, timestamp));
        let mut packet = vec![0; length];
        rx.read_exact(&mut packet).await?;
        let mut samples = vec![0i16; 1920];
        let count = decoder.decode(&packet, &mut samples, false)?;
        if count != 960 {
            return Err("Invalid audio duration".into());
        }
        let pcm: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
        let mut s = state.lock().map_err(|_| "Audio state unavailable")?;
        if s.audio.len() >= 6 {
            s.audio.pop_front();
        }
        s.audio.push_back(pcm);
    }
}
