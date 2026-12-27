mod advanced;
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
    fmt,
    process::{Command, Stdio},
    str::FromStr,
    sync::Arc,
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
        }
    }

    pub fn is_hardware(self) -> bool {
        self != Self::X264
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

fn all_encoders() -> [EncoderKind; 6] {
    [
        EncoderKind::Nvenc,
        EncoderKind::Qsv,
        EncoderKind::Amf,
        EncoderKind::MediaFoundation,
        EncoderKind::Vaapi,
        EncoderKind::X264,
    ]
}

fn preference() -> Vec<EncoderKind> {
    if cfg!(target_os = "linux") {
        vec![
            EncoderKind::Vaapi,
            EncoderKind::Nvenc,
            EncoderKind::Qsv,
            EncoderKind::X264,
        ]
    } else {
        vec![
            EncoderKind::Nvenc,
            EncoderKind::Qsv,
            EncoderKind::Amf,
            EncoderKind::MediaFoundation,
            EncoderKind::X264,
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

fn ffmpeg() -> Command {
    Command::new(std::env::var_os("RELAY_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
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
    let format = if kind == EncoderKind::X264 {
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
    command.args([
        "-fps_mode",
        "passthrough",
        "-movflags",
        "+empty_moov+default_base_moof+frag_every_frame",
        "-flush_packets",
        "1",
        "-f",
        "mp4",
        "pipe:1",
    ]);
    Pipe::spawn(command, OutputFormat::FragmentedMp4(VideoCodec::H264))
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
    pipe: Pipe,
    needs_idr: bool,
    last_timestamp: Option<MediaTime>,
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
        let pipe = decoder_pipe(&config, backend, codec)?;
        Ok(Self {
            codec,
            config,
            backend,
            pipe,
            needs_idr: true,
            last_timestamp: None,
        })
    }

    pub fn submit(&mut self, frame: &EncodedFrame) -> Result<()> {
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
        }
        if self.needs_idr && !frame.keyframe {
            return Err(MediaError::InvalidConfig(
                "decoder must start with an IDR".into(),
            ));
        }
        let data = if self.needs_idr {
            let mut bytes =
                Vec::with_capacity(self.config.parameter_sets.len() + frame.data.len() + 2);
            if self.codec == VideoCodec::Av1 {
                // Place the sequence header within the first temporal unit.
                bytes.extend_from_slice(&[0x12, 0x00]);
                bytes.extend_from_slice(&self.config.parameter_sets);
                bytes.extend_from_slice(
                    frame
                        .data
                        .strip_prefix(&[0x12, 0x00])
                        .unwrap_or(&frame.data),
                );
            } else {
                bytes.extend_from_slice(&self.config.parameter_sets);
                bytes.extend_from_slice(&frame.data);
            }
            Bytes::from(bytes)
        } else {
            frame.data.clone()
        };
        // A full decoder queue rejects input so the caller can retry without losing references.
        self.pipe.submit(data, frame.sequence, frame.timestamp)?;
        self.needs_idr = false;
        self.last_timestamp = Some(frame.timestamp);
        Ok(())
    }

    pub fn receive(&mut self, timeout: Duration) -> Result<Option<DecodedFrame>> {
        let Some(output) = self.pipe.receive(timeout)? else {
            return Ok(None);
        };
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
        Ok(())
    }
    pub fn finish(&self) {
        self.pipe.finish();
    }
    pub fn is_finished(&self) -> bool {
        self.pipe.finished()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
