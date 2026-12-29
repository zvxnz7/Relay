mod advanced;
mod flv;
mod mp4;
pub use advanced::{AdvancedEncoder, decoder_codecs};
#[cfg(feature = "native-ffmpeg")]
mod native;
mod pipe;
#[cfg(all(feature = "native-ffmpeg", windows))]
pub use native::{D3d11Frame, NativeGpuEncoder};
#[cfg(feature = "native-ffmpeg")]
pub use native::{NativeDecodedFrame, NativeDecoder, NativeEncoder, native_encoder_capabilities};

use crate::{MediaError, MediaTime, RawFrame, Result, Size};
use bytes::Bytes;
use pipe::{OutputFormat, Pipe};
use std::{
    collections::VecDeque,
    fmt,
    path::PathBuf,
    process::{Command, Stdio},
    str::FromStr,
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

/// Codec identifiers used by the low-latency FFmpeg pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
}

impl VideoCodec {
    pub fn wire_id(self) -> u8 {
        match self {
            Self::H264 => 0,
            Self::Hevc => 1,
            Self::Av1 => 2,
        }
    }
    pub fn from_wire(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::H264),
            1 => Some(Self::Hevc),
            2 => Some(Self::Av1),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::Av1 => "AV1",
        }
    }
    pub fn bit(self) -> u8 {
        1 << self.wire_id()
    }
}

/// H.264 implementations exposed by the local FFmpeg executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderKind {
    Nvenc,
    Qsv,
    Amf,
    MediaFoundation,
    Vaapi,
    X264,
    OpenH264,
}

impl EncoderKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
            Self::MediaFoundation => "h264_mf",
            Self::Vaapi => "h264_vaapi",
            Self::X264 => "libx264",
            Self::OpenH264 => "libopenh264",
        }
    }

    pub fn is_hardware(self) -> bool {
        !matches!(self, Self::X264 | Self::OpenH264)
    }
}

impl fmt::Display for EncoderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for EncoderKind {
    type Err = MediaError;
    fn from_str(value: &str) -> Result<Self> {
        all_encoders()
            .into_iter()
            .find(|k| k.name() == value)
            .ok_or_else(|| MediaError::InvalidConfig(format!("unknown encoder {value}")))
    }
}

fn all_encoders() -> [EncoderKind; 7] {
    [
        EncoderKind::Nvenc,
        EncoderKind::Qsv,
        EncoderKind::Amf,
        EncoderKind::MediaFoundation,
        EncoderKind::Vaapi,
        EncoderKind::X264,
        EncoderKind::OpenH264,
    ]
}

fn preference() -> Vec<EncoderKind> {
    if cfg!(target_os = "linux") {
        vec![
            EncoderKind::Vaapi,
            EncoderKind::Nvenc,
            EncoderKind::Qsv,
            EncoderKind::X264,
            EncoderKind::OpenH264,
        ]
    } else {
        vec![
            EncoderKind::Nvenc,
            EncoderKind::Qsv,
            EncoderKind::Amf,
            EncoderKind::MediaFoundation,
            EncoderKind::X264,
            EncoderKind::OpenH264,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderChoice {
    Auto,
    Explicit(EncoderKind),
}

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub input_size: Size,
    pub output_size: Size,
    pub fps: u32,
    /// Average target in bits per second.
    pub bitrate: u32,
    pub choice: EncoderChoice,
}

impl EncoderConfig {
    pub fn validate(&self) -> Result<()> {
        self.input_size.bgra_len()?;
        self.output_size.bgra_len()?;
        if !self.output_size.width.is_multiple_of(2) || !self.output_size.height.is_multiple_of(2) {
            return Err(MediaError::InvalidConfig(
                "H.264 4:2:0 output dimensions must be even".into(),
            ));
        }
        if !(1..=240).contains(&self.fps) || !(100_000..=200_000_000).contains(&self.bitrate) {
            return Err(MediaError::InvalidConfig(
                "fps must be 1..=240 and bitrate 100000..=200000000".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct EncoderInfo {
    pub kind: EncoderKind,
    /// Whether this FFmpeg build contains the encoder. Drivers may still be unavailable.
    pub compiled: bool,
}

static BUNDLED_FFMPEG: OnceLock<PathBuf> = OnceLock::new();

/// Configure the application-owned media executable before starting sessions.
pub fn configure_bundled_ffmpeg(path: PathBuf) -> Result<()> {
    if !path.is_file() {
        return Err(MediaError::InvalidConfig(
            "bundled FFmpeg is missing".into(),
        ));
    }
    if let Some(existing) = BUNDLED_FFMPEG.get() {
        if existing != &path {
            return Err(MediaError::InvalidConfig(
                "bundled FFmpeg is already configured".into(),
            ));
        }
        return Ok(());
    }
    BUNDLED_FFMPEG
        .set(path)
        .map_err(|_| MediaError::InvalidConfig("bundled FFmpeg was configured concurrently".into()))
}

fn ffmpeg() -> Command {
    let executable = std::env::var_os("RELAY_FFMPEG")
        .or_else(|| BUNDLED_FFMPEG.get().map(|path| path.as_os_str().to_owned()))
        .unwrap_or_else(|| "ffmpeg".into());
    let command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        command
    }
}

pub fn list_encoders() -> Result<Vec<EncoderInfo>> {
    let output = ffmpeg()
        .args(["-hide_banner", "-encoders"])
        .output()
        .map_err(|e| MediaError::Codec(format!("cannot run FFmpeg: {e}")))?;
    if !output.status.success() {
        return Err(MediaError::Codec(format!(
            "FFmpeg encoder listing failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(all_encoders()
        .into_iter()
        .map(|kind| EncoderInfo {
            kind,
            compiled: text.lines().any(|line| {
                let mut fields = line.split_whitespace();
                fields.next().is_some_and(|flags| flags.starts_with('V'))
                    && fields.next() == Some(kind.name())
            }),
        })
        .collect())
}

/// Exercise an encoder with one synthetic frame at the requested size.
/// A successful probe proves that this FFmpeg invocation can initialize and encode.
pub fn probe_encoder(kind: EncoderKind, config: &EncoderConfig) -> Result<()> {
    config.validate()?;
    if (kind == EncoderKind::Vaapi && !cfg!(target_os = "linux"))
        || (kind == EncoderKind::MediaFoundation && !cfg!(windows))
    {
        return Err(MediaError::Unsupported(format!(
            "{kind} is unavailable on this platform"
        )));
    }
    let size = config.output_size;
    let mut command = ffmpeg();
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-filter_threads",
        "1",
    ]);
    add_device(&mut command, kind);
    command.args([
        "-f",
        "lavfi",
        "-i",
        &format!(
            "color=c=black:s={}x{}:r={}",
            size.width, size.height, config.fps
        ),
        "-frames:v",
        "1",
    ]);
    add_encoder(&mut command, kind, config, size);
    command
        .args(["-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| MediaError::Codec(format!("cannot start FFmpeg probe: {e}")))?;
    // Drain stderr independently so a verbose driver cannot fill the pipe.
    let stderr = child.stderr.take().expect("probe stderr piped");
    let reader = thread::spawn(move || {
        use std::io::Read;
        let mut bytes = Vec::new();
        let _ = stderr.take(16_384).read_to_end(&mut bytes);
        bytes
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(MediaError::Codec(format!("{kind} probe timed out")));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stderr = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(MediaError::Codec(format!(
            "{kind} probe failed: {}",
            String::from_utf8_lossy(&stderr).trim()
        )));
    }
    Ok(())
}

fn select_encoder(
    config: &EncoderConfig,
    available: &[EncoderInfo],
    mut probe: impl FnMut(EncoderKind) -> Result<()>,
) -> Result<EncoderKind> {
    let candidates = match config.choice {
        EncoderChoice::Auto => preference(),
        EncoderChoice::Explicit(kind) => vec![kind],
    };
    let mut failures = Vec::new();
    for kind in candidates {
        if !available
            .iter()
            .any(|info| info.kind == kind && info.compiled)
        {
            failures.push(format!("{kind} is not compiled in"));
            continue;
        }
        match probe(kind) {
            Ok(()) => return Ok(kind),
            Err(error) => failures.push(error.to_string()),
        }
    }
    Err(MediaError::Codec(format!(
        "no usable H.264 encoder: {}",
        failures.join("; ")
    )))
}

fn add_device(command: &mut Command, kind: EncoderKind) {
    if kind == EncoderKind::Vaapi {
        let device =
            std::env::var("RELAY_VAAPI_DEVICE").unwrap_or_else(|_| "/dev/dri/renderD128".into());
        command.args(["-vaapi_device", &device]);
    }
}

fn add_encoder(command: &mut Command, kind: EncoderKind, config: &EncoderConfig, input: Size) {
    let out = config.output_size;
    let format = if matches!(kind, EncoderKind::X264 | EncoderKind::OpenH264) {
        "yuv420p"
    } else {
        "nv12"
    };
    let mut filter = format!(
        "scale={}:{}:flags=fast_bilinear:in_range=pc:out_range=tv:out_color_matrix=bt709,format={format}",
        out.width, out.height
    );
    if kind == EncoderKind::Vaapi {
        filter.push_str(",hwupload");
    }
    let _ = input; // Input geometry is supplied to the demuxer.
    command.args([
        "-vf",
        &filter,
        "-c:v",
        kind.name(),
        "-bf",
        "0",
        "-g",
        &(config.fps * 2).to_string(),
        "-b:v",
        &config.bitrate.to_string(),
        "-maxrate",
        &config.bitrate.to_string(),
        "-bufsize",
        &(config.bitrate / 4).to_string(),
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_range",
        "tv",
    ]);
    match kind {
        EncoderKind::Nvenc => {
            command.args([
                "-preset",
                "p2",
                "-tune",
                "ull",
                "-zerolatency",
                "1",
                "-delay",
                "0",
                "-rc",
                "cbr",
            ]);
        }
        EncoderKind::Qsv => {
            command.args([
                "-preset",
                "veryfast",
                "-async_depth",
                "1",
                "-look_ahead",
                "0",
            ]);
        }
        EncoderKind::Amf => {
            command.args(["-usage", "ultralowlatency", "-quality", "speed"]);
        }
        EncoderKind::MediaFoundation => {
            command.args([
                "-hw_encoding",
                "1",
                "-scenario",
                "display_remoting",
                "-rate_control",
                "cbr",
            ]);
        }
        EncoderKind::Vaapi => {}
        EncoderKind::X264 => {
            command.args([
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-threads",
                "2",
            ]);
        }
        EncoderKind::OpenH264 => {
            command.args(["-profile:v", "constrained_baseline", "-rc_mode", "bitrate"]);
        }
    }
}

fn encoder_pipe(config: &EncoderConfig, kind: EncoderKind) -> Result<Pipe> {
    let mut command = ffmpeg();
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-filter_threads",
        "1",
    ]);
    add_device(&mut command, kind);
    command.args([
        "-f",
        "rawvideo",
        "-pixel_format",
        "bgra",
        "-video_size",
        &format!("{}x{}", config.input_size.width, config.input_size.height),
        "-framerate",
        &config.fps.to_string(),
        "-i",
        "pipe:0",
        "-an",
    ]);
    add_encoder(&mut command, kind, config, config.input_size);
    command.args(["-fps_mode", "passthrough", "-flush_packets", "1"]);
    // MOV flushes the previous fragment when the next packet arrives, even
    // with frag_every_frame. A video-only FLV tag emits immediately, so an
    // isolated desktop update need not wait for another capture tick.
    if flv::available()? {
        command.args([
            "-flvflags",
            "no_metadata+no_sequence_end+no_duration_filesize",
            "-f",
            "flv",
            "pipe:1",
        ]);
        Pipe::spawn(command, OutputFormat::FlvAvc)
    } else {
        command.args([
            "-movflags",
            "+empty_moov+default_base_moof+frag_every_frame",
            "-f",
            "mp4",
            "pipe:1",
        ]);
        Pipe::spawn(command, OutputFormat::FragmentedMp4(VideoCodec::H264))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecConfig {
    pub size: Size,
    /// Annex B SPS and PPS, including start codes.
    pub parameter_sets: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct EncodedFrame {
    pub sequence: u64,
    pub timestamp: MediaTime,
    /// Equal to timestamp for this low-latency, no-reordering pipeline.
    pub decode_timestamp: MediaTime,
    pub keyframe: bool,
    /// One Annex B access unit. IDRs include SPS and PPS.
    pub data: Bytes,
    /// Present on IDR frames.
    pub config: Option<CodecConfig>,
    /// Submission to complete packet receipt, including queue and pipe time.
    pub encode_latency: Duration,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EncoderStats {
    pub submitted: u64,
    pub dropped: u64,
    pub encoded: u64,
    pub bytes: u64,
    pub total_encode_latency: Duration,
}

pub struct Encoder {
    config: EncoderConfig,
    kind: EncoderKind,
    pipe: Option<Pipe>,
    stats: EncoderStats,
    outstanding: u64,
    last_timestamp: Option<MediaTime>,
}

impl Encoder {
    pub fn new(config: EncoderConfig) -> Result<Self> {
        config.validate()?;
        let available = list_encoders()?;
        let kind = select_encoder(&config, &available, |kind| probe_encoder(kind, &config))?;
        let pipe = encoder_pipe(&config, kind)?;
        Ok(Self {
            config,
            kind,
            pipe: Some(pipe),
            stats: EncoderStats::default(),
            outstanding: 0,
            last_timestamp: None,
        })
    }

    pub fn kind(&self) -> EncoderKind {
        self.kind
    }
    pub fn config(&self) -> &EncoderConfig {
        &self.config
    }
    pub fn stats(&self) -> EncoderStats {
        self.stats
    }

    /// Enqueues a frame. A stale queued frame is evicted if necessary.
    pub fn submit(&mut self, frame: RawFrame) -> Result<()> {
        if frame.size != self.config.input_size || frame.pixels.len() != frame.size.bgra_len()? {
            return Err(MediaError::InvalidConfig(
                "frame does not match encoder input size".into(),
            ));
        }
        if self.last_timestamp.is_some_and(|t| frame.timestamp <= t) {
            return Err(MediaError::InvalidConfig(
                "frame timestamps must increase".into(),
            ));
        }
        let dropped = self.pipe.as_ref().ok_or(MediaError::Closed)?.submit(
            frame.pixels,
            frame.sequence,
            frame.timestamp,
        )?;
        self.last_timestamp = Some(frame.timestamp);
        self.stats.submitted += 1;
        self.outstanding += 1;
        if dropped {
            self.stats.dropped += 1;
            self.outstanding = self.outstanding.saturating_sub(1);
        }
        Ok(())
    }

    /// Single consumer wakeup. Drain available output and acquire a fresh
    /// signal after any operation that might replace the codec process.
    pub fn output_ready(&self) -> Result<std::sync::Arc<tokio::sync::Notify>> {
        let pipe = self.pipe.as_ref().ok_or(MediaError::Closed)?;
        Ok(pipe.ready.clone())
    }

    pub fn receive(&mut self, timeout: Duration) -> Result<Option<EncodedFrame>> {
        let Some(output) = self
            .pipe
            .as_ref()
            .ok_or(MediaError::Closed)?
            .receive(timeout)?
        else {
            return Ok(None);
        };
        let avc = output
            .avc
            .ok_or_else(|| MediaError::Codec("missing H.264 configuration".into()))?;
        self.stats.encoded += 1;
        self.stats.bytes += output.bytes.len() as u64;
        self.stats.total_encode_latency += output.latency;
        self.outstanding = self.outstanding.saturating_sub(1);
        let config = output.keyframe.then_some(CodecConfig {
            size: self.config.output_size,
            parameter_sets: avc.parameter_sets,
        });
        Ok(Some(EncodedFrame {
            sequence: output.sequence,
            timestamp: output.timestamp,
            decode_timestamp: output.timestamp,
            keyframe: output.keyframe,
            data: output.bytes.into(),
            config,
            encode_latency: output.latency,
        }))
    }

    /// Restart the encoder so the next submitted frame is an IDR. In-flight frames are discarded.
    pub fn request_keyframe(&mut self) -> Result<()> {
        self.restart(self.config.clone())
    }

    /// Apply a new bitrate by restarting the codec. The next frame is an IDR.
    pub fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        let mut config = self.config.clone();
        config.bitrate = bitrate;
        self.restart(config)
    }

    /// Reconfigure dimensions or rate. In-flight frames are discarded.
    pub fn reconfigure(&mut self, config: EncoderConfig) -> Result<()> {
        config.validate()?;
        // Release the previous encoder before probing another hardware session.
        // A failed probe leaves this encoder stopped.
        self.pipe.take();
        self.stats.dropped += self.outstanding;
        self.outstanding = 0;
        let kind = select_encoder(&config, &list_encoders()?, |kind| {
            probe_encoder(kind, &config)
        })?;
        let pipe = encoder_pipe(&config, kind)?;
        self.kind = kind;
        self.config = config;
        self.pipe = Some(pipe);
        Ok(())
    }

    fn restart(&mut self, config: EncoderConfig) -> Result<()> {
        config.validate()?;
        self.pipe.take();
        self.stats.dropped += self.outstanding;
        self.outstanding = 0;
        self.pipe = Some(encoder_pipe(&config, self.kind)?);
        self.config = config;
        Ok(())
    }

    /// Stop accepting frames and flush the codec. Continue receiving until finished.
    pub fn finish(&self) {
        if let Some(pipe) = &self.pipe {
            pipe.finish();
        }
    }
    pub fn is_finished(&self) -> bool {
        self.pipe.as_ref().is_none_or(Pipe::finished)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecoderBackend {
    Software,
    Auto,
    D3d11va,
    Vaapi,
}

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub frame: RawFrame,
    /// Submission to complete BGRA frame receipt.
    pub decode_latency: Duration,
}

/// Limit the compressed history retained for a hardware-to-software restart.
/// A new keyframe starts a fresh history after either limit is reached.
const MAX_REPLAY_BYTES: usize = 32 * 1024 * 1024;
const MAX_REPLAY_FRAMES: usize = 512;

#[derive(Default)]
struct DecodeHistory {
    frames: VecDeque<EncodedFrame>,
    bytes: usize,
}

impl DecodeHistory {
    fn remember(history: &mut Option<Self>, frame: &EncodedFrame) {
        if frame.keyframe {
            *history = Some(Self::default());
        }
        let Some(current) = history.as_mut() else {
            return;
        };
        let size = frame
            .data
            .len()
            .saturating_add(frame.config.as_ref().map_or(0, |c| c.parameter_sets.len()));
        if current.frames.len() >= MAX_REPLAY_FRAMES
            || size > MAX_REPLAY_BYTES.saturating_sub(current.bytes)
        {
            *history = None;
            return;
        }
        current.bytes += size;
        current.frames.push_back(frame.clone());
    }
}

fn automatic_decoder_backend() -> DecoderBackend {
    #[cfg(target_os = "linux")]
    {
        // FFmpeg's generic `auto` can load unavailable CUDA/VA libraries even
        // on a headless machine. Try VA-API only with an accessible render node.
        let device =
            std::env::var_os("RELAY_VAAPI_DEVICE").unwrap_or_else(|| "/dev/dri/renderD128".into());
        if std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(device)
            .is_ok()
        {
            return DecoderBackend::Vaapi;
        }
        DecoderBackend::Software
    }
    #[cfg(not(target_os = "linux"))]
    {
        DecoderBackend::Auto
    }
}

fn decoder_pipe(config: &CodecConfig, backend: DecoderBackend, codec: VideoCodec) -> Result<Pipe> {
    config.size.bgra_len()?;
    if config.parameter_sets.is_empty() {
        return Err(MediaError::InvalidConfig(
            "missing H.264 parameter sets".into(),
        ));
    }
    let mut command = ffmpeg();
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-filter_threads",
        "1",
    ]);
    let download = match backend {
        DecoderBackend::Software => "",
        DecoderBackend::Auto => {
            command.args(["-hwaccel", "auto"]);
            ""
        }
        DecoderBackend::D3d11va => {
            if !cfg!(windows) {
                return Err(MediaError::Unsupported("D3D11VA requires Windows".into()));
            }
            command.args(["-hwaccel", "d3d11va", "-hwaccel_output_format", "d3d11"]);
            "hwdownload,format=nv12,"
        }
        DecoderBackend::Vaapi => {
            if !cfg!(target_os = "linux") {
                return Err(MediaError::Unsupported("VA-API requires Linux".into()));
            }
            let device = std::env::var("RELAY_VAAPI_DEVICE")
                .unwrap_or_else(|_| "/dev/dri/renderD128".into());
            command.args([
                "-hwaccel",
                "vaapi",
                "-hwaccel_device",
                &device,
                "-hwaccel_output_format",
                "vaapi",
            ]);
            "hwdownload,format=nv12,"
        }
    };
    command.args([
        "-threads",
        "1",
        "-probesize",
        "32",
        "-analyzeduration",
        "0",
        "-f",
        match codec {
            VideoCodec::H264 => "h264",
            VideoCodec::Hevc => "hevc",
            VideoCodec::Av1 => "obu",
        },
        "-i",
        "pipe:0",
        "-an",
        "-vf",
        &format!(
            "{download}scale={}:{}:flags=fast_bilinear:in_color_matrix=bt709:out_range=pc",
            config.size.width, config.size.height
        ),
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "bgra",
        // FFmpeg output frame threading otherwise holds completed pictures.
        "-threads:v",
        "1",
        "-flush_packets",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    Pipe::spawn(command, OutputFormat::Bgra(config.size))
}

/// H.264 decoder for ordered, non-reordered access units. A new IDR can change resolution.
pub struct Decoder {
    codec: VideoCodec,
    config: CodecConfig,
    backend: DecoderBackend,
    auto_fallback: bool,
    pipe: Pipe,
    needs_idr: bool,
    last_timestamp: Option<MediaTime>,
    last_output: Option<MediaTime>,
    history: Option<DecodeHistory>,
    replay: VecDeque<EncodedFrame>,
    finishing: bool,
}

fn decoder_packet(
    codec: VideoCodec,
    config: &CodecConfig,
    frame: &EncodedFrame,
    prefix: bool,
) -> Bytes {
    // Mark the boundary of this complete access unit on the local Annex B
    // pipe so the parser need not wait for the next desktop update.
    if codec == VideoCodec::H264 {
        let header = if prefix {
            config.parameter_sets.as_ref()
        } else {
            &[]
        };
        let mut bytes = Vec::with_capacity(header.len() + frame.data.len() + 6);
        bytes.extend_from_slice(header);
        bytes.extend_from_slice(&frame.data);
        bytes.extend_from_slice(&[0, 0, 0, 1, 9, 0xf0]);
        return Bytes::from(bytes);
    }
    if !prefix {
        return frame.data.clone();
    }
    let mut bytes = Vec::with_capacity(config.parameter_sets.len() + frame.data.len() + 2);
    if codec == VideoCodec::Av1 {
        // Place the sequence header within the first temporal unit.
        bytes.extend_from_slice(&[0x12, 0x00]);
        bytes.extend_from_slice(&config.parameter_sets);
        bytes.extend_from_slice(
            frame
                .data
                .strip_prefix(&[0x12, 0x00])
                .unwrap_or(&frame.data),
        );
    } else {
        bytes.extend_from_slice(&config.parameter_sets);
        bytes.extend_from_slice(&frame.data);
    }
    Bytes::from(bytes)
}

impl Decoder {
    pub fn new(config: CodecConfig, backend: DecoderBackend) -> Result<Self> {
        Self::new_for_codec(config, backend, VideoCodec::H264)
    }

    pub fn new_for_codec(
        config: CodecConfig,
        backend: DecoderBackend,
        codec: VideoCodec,
    ) -> Result<Self> {
        let requested_auto = backend == DecoderBackend::Auto;
        let backend = if requested_auto {
            automatic_decoder_backend()
        } else {
            backend
        };
        let pipe = decoder_pipe(&config, backend, codec)?;
        Ok(Self {
            codec,
            config,
            backend,
            auto_fallback: requested_auto && backend != DecoderBackend::Software,
            pipe,
            needs_idr: true,
            last_timestamp: None,
            last_output: None,
            history: None,
            replay: VecDeque::new(),
            finishing: false,
        })
    }

    /// Restart with software decoding from the most recent complete GOP.
    fn fallback(&mut self, failure: MediaError) -> Result<()> {
        if !self.auto_fallback || (!self.needs_idr && self.history.is_none()) {
            return Err(failure);
        }
        let pipe = decoder_pipe(&self.config, DecoderBackend::Software, self.codec)?;
        tracing::warn!(%failure, "Hardware decoding failed; restarting with software decoding");
        self.pipe = pipe;
        self.backend = DecoderBackend::Software;
        self.auto_fallback = false;
        self.needs_idr = true;
        self.replay = self.history.take().map_or_else(VecDeque::new, |h| h.frames);
        Ok(())
    }

    /// Replay without evicting dependent compressed frames. Callers retry on
    /// backpressure while the decoder consumes its bounded input queue.
    fn pump_replay(&mut self) -> Result<()> {
        while let Some(frame) = self.replay.front() {
            let data = decoder_packet(self.codec, &self.config, frame, self.needs_idr);
            match self.pipe.submit(data, frame.sequence, frame.timestamp) {
                Ok(_) => {
                    self.replay.pop_front();
                    self.needs_idr = false;
                }
                Err(MediaError::Backpressure) => break,
                Err(error) => return Err(error),
            }
        }
        if self.finishing && self.replay.is_empty() {
            self.pipe.finish();
        }
        Ok(())
    }

    pub fn submit(&mut self, frame: &EncodedFrame) -> Result<()> {
        if self.finishing {
            return Err(MediaError::Closed);
        }
        self.pump_replay()?;
        if !self.replay.is_empty() {
            return Err(MediaError::Backpressure);
        }
        if frame.decode_timestamp != frame.timestamp {
            return Err(MediaError::Unsupported(
                "reordered H.264 frames require a timestamp-aware decoder".into(),
            ));
        }
        if self.last_timestamp.is_some_and(|t| frame.timestamp <= t) {
            return Err(MediaError::InvalidConfig(
                "decoder timestamps must increase".into(),
            ));
        }
        if let Some(config) = &frame.config
            && config != &self.config
        {
            if !frame.keyframe {
                return Err(MediaError::InvalidConfig(
                    "decoder configuration change requires an IDR".into(),
                ));
            }
            let pipe = decoder_pipe(config, self.backend, self.codec)?;
            self.pipe = pipe;
            self.config = config.clone();
            self.needs_idr = true;
            self.history = None;
        }
        if self.needs_idr && !frame.keyframe {
            return Err(MediaError::InvalidConfig(
                "decoder must start with an IDR".into(),
            ));
        }
        loop {
            let data = decoder_packet(self.codec, &self.config, frame, self.needs_idr);
            match self.pipe.submit(data, frame.sequence, frame.timestamp) {
                Ok(_) => break,
                Err(MediaError::Backpressure) => return Err(MediaError::Backpressure),
                Err(error) => {
                    self.fallback(error)?;
                    self.pump_replay()?;
                    if !self.replay.is_empty() {
                        return Err(MediaError::Backpressure);
                    }
                    if self.needs_idr && !frame.keyframe {
                        return Err(MediaError::InvalidConfig(
                            "decoder must start with an IDR".into(),
                        ));
                    }
                }
            }
        }
        self.needs_idr = false;
        self.last_timestamp = Some(frame.timestamp);
        if self.auto_fallback {
            DecodeHistory::remember(&mut self.history, frame);
        }
        Ok(())
    }

    /// Single consumer wakeup. Drain available output and acquire a fresh
    /// signal after any operation that might replace the codec process.
    pub fn output_ready(&self) -> Result<std::sync::Arc<tokio::sync::Notify>> {
        let pipe = &self.pipe;
        Ok(pipe.ready.clone())
    }

    pub fn receive(&mut self, timeout: Duration) -> Result<Option<DecodedFrame>> {
        self.pump_replay()?;
        let output = match self.pipe.receive(timeout) {
            Ok(output) => output,
            Err(error) => {
                self.fallback(error)?;
                self.pump_replay()?;
                return Ok(None);
            }
        };
        let Some(output) = output else {
            return Ok(None);
        };
        // Replaying the GOP may decode frames that were already presented.
        if self
            .last_output
            .is_some_and(|last| output.timestamp <= last)
        {
            return Ok(None);
        }
        self.last_output = Some(output.timestamp);
        Ok(Some(DecodedFrame {
            frame: RawFrame::new(
                self.config.size,
                output.sequence,
                output.timestamp,
                output.bytes,
            )?,
            decode_latency: output.latency,
        }))
    }

    /// Recover from a damaged stream or a transport discontinuity. Submit a fresh IDR next.
    pub fn reset(&mut self, config: CodecConfig) -> Result<()> {
        let pipe = decoder_pipe(&config, self.backend, self.codec)?;
        self.pipe = pipe;
        self.config = config;
        self.needs_idr = true;
        self.last_timestamp = None;
        self.last_output = None;
        self.history = None;
        self.replay.clear();
        self.finishing = false;
        Ok(())
    }
    pub fn finish(&mut self) {
        self.finishing = true;
        if self.replay.is_empty() {
            self.pipe.finish();
        }
    }
    pub fn is_finished(&self) -> bool {
        self.replay.is_empty() && self.pipe.finished()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(sequence: u64, keyframe: bool) -> EncodedFrame {
        EncodedFrame {
            sequence,
            timestamp: MediaTime(sequence * 33_333),
            decode_timestamp: MediaTime(sequence * 33_333),
            keyframe,
            data: Bytes::from_static(b"frame"),
            config: None,
            encode_latency: Duration::ZERO,
        }
    }

    #[test]
    fn h264_parser_boundaries_are_local_and_preserve_the_wire_data() {
        let config = CodecConfig {
            size: Size::new(32, 32).unwrap(),
            parameter_sets: Arc::from(&b"sets"[..]),
        };
        let frame = packet(1, true);
        let boundary = [0, 0, 0, 1, 9, 0xf0];
        let first = decoder_packet(VideoCodec::H264, &config, &frame, true);
        assert_eq!(first.strip_suffix(&boundary[..]), Some(&b"setsframe"[..]));
        let later = decoder_packet(VideoCodec::H264, &config, &frame, false);
        assert_eq!(later.strip_suffix(&boundary[..]), Some(&b"frame"[..]));
        for codec in [VideoCodec::Av1, VideoCodec::Hevc] {
            assert_eq!(decoder_packet(codec, &config, &frame, false), frame.data);
        }
        assert_eq!(frame.data.as_ref(), b"frame");
    }

    #[test]
    fn decode_history_is_bounded_and_resumes_at_keyframes() {
        let mut history = None;
        DecodeHistory::remember(&mut history, &packet(0, false));
        assert!(history.is_none());
        for sequence in 0..MAX_REPLAY_FRAMES {
            DecodeHistory::remember(&mut history, &packet(sequence as u64, sequence == 0));
        }
        assert_eq!(history.as_ref().unwrap().frames.len(), MAX_REPLAY_FRAMES);
        DecodeHistory::remember(&mut history, &packet(MAX_REPLAY_FRAMES as u64, false));
        assert!(history.is_none());
        DecodeHistory::remember(&mut history, &packet(900, true));
        assert_eq!(history.as_ref().unwrap().frames.len(), 1);
        history.as_mut().unwrap().bytes = MAX_REPLAY_BYTES;
        DecodeHistory::remember(&mut history, &packet(901, false));
        assert!(history.is_none());
    }

    #[test]
    #[ignore = "requires FFmpeg with libopenh264"]
    fn automatic_decoder_replays_after_device_failure() {
        let size = Size {
            width: 128,
            height: 96,
        };
        let mut config = config();
        config.input_size = size;
        config.output_size = size;
        config.choice = EncoderChoice::Explicit(EncoderKind::OpenH264);
        let mut encoder = Encoder::new(config).unwrap();
        let mut packets = Vec::new();
        for sequence in 0..6 {
            let frame = RawFrame::new(
                size,
                sequence,
                MediaTime(sequence * 33_333),
                vec![120; size.bgra_len().unwrap()],
            )
            .unwrap();
            encoder.submit(frame).unwrap();
            thread::sleep(Duration::from_millis(35));
            while let Some(packet) = encoder.receive(Duration::ZERO).unwrap() {
                packets.push(packet);
            }
        }
        encoder.finish();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(packet) = encoder.receive(Duration::from_millis(50)).unwrap() {
                packets.push(packet);
            } else if encoder.is_finished() {
                break;
            }
            assert!(Instant::now() < deadline);
        }
        assert!(packets.len() >= 3 && packets[0].keyframe);
        let mut decoder =
            Decoder::new(packets[0].config.clone().unwrap(), DecoderBackend::Software).unwrap();
        // Simulate an automatically selected device that fails after presenting a frame.
        decoder.auto_fallback = true;
        let mut presented = Vec::new();
        for packet in &packets {
            loop {
                match decoder.submit(packet) {
                    Ok(()) => break,
                    Err(MediaError::Backpressure) => {
                        if let Some(frame) = decoder.receive(Duration::from_millis(20)).unwrap() {
                            presented.push(frame.frame.timestamp);
                        }
                    }
                    Err(error) => panic!("decoder submit failed: {error}"),
                }
                assert!(Instant::now() < deadline);
            }
            if let Some(frame) = decoder.receive(Duration::from_millis(30)).unwrap() {
                presented.push(frame.frame.timestamp);
            }
        }
        while presented.is_empty() {
            if let Some(frame) = decoder.receive(Duration::from_millis(50)).unwrap() {
                presented.push(frame.frame.timestamp);
            }
            assert!(Instant::now() < deadline);
        }
        decoder
            .fallback(MediaError::Codec("simulated device loss".into()))
            .unwrap();
        decoder.finish();
        loop {
            if let Some(frame) = decoder.receive(Duration::from_millis(50)).unwrap() {
                presented.push(frame.frame.timestamp);
            } else if decoder.is_finished() {
                break;
            }
            assert!(Instant::now() < deadline);
        }
        assert!(presented.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(
            presented.last(),
            packets.last().map(|packet| &packet.timestamp)
        );
    }
    fn config() -> EncoderConfig {
        EncoderConfig {
            input_size: Size {
                width: 128,
                height: 96,
            },
            output_size: Size {
                width: 128,
                height: 96,
            },
            fps: 30,
            bitrate: 1_000_000,
            choice: EncoderChoice::Auto,
        }
    }
    #[test]
    fn validates_configuration() {
        let mut c = config();
        assert!(c.validate().is_ok());
        c.output_size.width = 127;
        assert!(c.validate().is_err());
        c.output_size.width = 128;
        c.fps = 0;
        assert!(c.validate().is_err());
    }
    #[test]
    fn chooses_only_probed_encoders() {
        let available = all_encoders().map(|kind| EncoderInfo {
            kind,
            compiled: true,
        });
        let mut c = config();
        c.choice = EncoderChoice::Explicit(EncoderKind::Nvenc);
        assert!(
            select_encoder(&c, &available, |_| Err(MediaError::Codec(
                "driver unavailable".into()
            )))
            .is_err()
        );
        c.choice = EncoderChoice::Auto;
        let chosen = select_encoder(&c, &available, |k| {
            if k == EncoderKind::X264 {
                Ok(())
            } else {
                Err(MediaError::Closed)
            }
        })
        .unwrap();
        assert_eq!(chosen, EncoderKind::X264);
    }
}
