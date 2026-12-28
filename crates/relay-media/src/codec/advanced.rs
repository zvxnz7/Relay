//! FFmpeg HEVC and AV1 encoders. Hardware is selected only after an actual
//! encode probe. Software encoders are available for explicit diagnostics.
use super::mp4;
use super::{
    CodecConfig, EncodedFrame, EncoderConfig, MediaTime, RawFrame, Result, VideoCodec, ffmpeg,
    pipe::{OutputFormat, Pipe},
};
use crate::MediaError;
use std::{
    io::{Cursor, Read},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

fn names(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::Hevc if cfg!(target_os = "linux") => &["hevc_vaapi", "hevc_nvenc", "hevc_qsv"],
        VideoCodec::Hevc => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_mf"],
        VideoCodec::Av1 if cfg!(target_os = "linux") => &["av1_vaapi", "av1_nvenc", "av1_qsv"],
        VideoCodec::Av1 => &["av1_nvenc", "av1_qsv", "av1_amf", "av1_mf"],
        VideoCodec::H264 => &[],
    }
}

fn listed(text: &str, name: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|f| f.starts_with('V')) && words.next() == Some(name)
    })
}

/// The mask contains only decoders advertised by this FFmpeg installation.
/// H.264 remains mandatory for interoperable fallback.
pub fn decoder_codecs() -> Result<u8> {
    let output = ffmpeg()
        .args(["-hide_banner", "-decoders"])
        .output()
        .map_err(|e| MediaError::Codec(format!("cannot list FFmpeg decoders: {e}")))?;
    if !output.status.success() {
        return Err(MediaError::Codec("cannot list FFmpeg decoders".into()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut mask = 0;
    if listed(&text, "h264") {
        mask |= VideoCodec::H264.bit();
    }
    if listed(&text, "hevc") {
        mask |= VideoCodec::Hevc.bit();
    }
    if listed(&text, "libdav1d") || listed(&text, "libaom-av1") {
        mask |= VideoCodec::Av1.bit();
    }
    if mask & 1 == 0 {
        return Err(MediaError::Codec("FFmpeg lacks the H.264 decoder".into()));
    }
    Ok(mask)
}

fn configure(cmd: &mut std::process::Command, config: &EncoderConfig, name: &str) {
    let out = config.output_size;
    let software = matches!(name, "libx265" | "libaom-av1");
    let vaapi = name.ends_with("_vaapi");
    let pixel = if software { "yuv420p" } else { "nv12" };
    let mut filter = format!(
        "scale={}:{}:flags=fast_bilinear:in_range=pc:out_range=tv:out_color_matrix=bt709,format={pixel}",
        out.width, out.height
    );
    if vaapi {
        filter.push_str(",hwupload");
    }
    cmd.args([
        "-vf",
        &filter,
        "-c:v",
        name,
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
    if name.ends_with("_nvenc") {
        cmd.args([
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
    } else if name.ends_with("_qsv") {
        cmd.args([
            "-preset",
            "veryfast",
            "-async_depth",
            "1",
            "-look_ahead",
            "0",
        ]);
    } else if name.ends_with("_amf") {
        cmd.args(["-usage", "ultralowlatency", "-quality", "speed"]);
    } else if name.ends_with("_mf") {
        cmd.args(["-hw_encoding", "1", "-rate_control", "cbr"]);
    } else if name == "libx265" {
        cmd.args([
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-x265-params",
            "pools=1:frame-threads=1:open-gop=0:log-level=error",
        ]);
    } else if name == "libaom-av1" {
        cmd.args([
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-threads",
            "2",
            "-lag-in-frames",
            "0",
        ]);
    }
}

fn base(name: &str) -> std::process::Command {
    let mut command = ffmpeg();
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-filter_threads",
        "1",
    ]);
    if name.ends_with("_vaapi") {
        let device =
            std::env::var("RELAY_VAAPI_DEVICE").unwrap_or_else(|_| "/dev/dri/renderD128".into());
        command.args(["-vaapi_device", &device]);
    }
    command
}

fn probe(config: &EncoderConfig, codec: VideoCodec, name: &str) -> Result<()> {
    let size = config.input_size;
    let mut command = base(name);
    command.args([
        "-f",
        "lavfi",
        "-i",
        &format!(
            "color=c=black:s={}x{}:r={},format=bgra",
            size.width, size.height, config.fps
        ),
        "-frames:v",
        "1",
    ]);
    configure(&mut command, config, name);
    let mut child = command
        .args([
            "-movflags",
            "+empty_moov+default_base_moof+frag_every_frame",
            "-f",
            "mp4",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| MediaError::Codec(format!("cannot probe {name}: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| MediaError::Codec("missing probe output".into()))?;
    // Drain concurrently so a large first picture cannot block the encoder.
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(20 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Ok(status);
        }
        if start.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            break Err(MediaError::Codec(format!("{name} probe timed out")));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let bytes = reader
        .join()
        .map_err(|_| MediaError::Codec("probe reader failed".into()))??;
    if !status?.success() || bytes.len() > 20 * 1024 * 1024 {
        return Err(MediaError::Codec(format!("{name} probe failed")));
    }
    validate_probe(&bytes, codec)
}

// Probe the actual fragmented output as well as encoder initialization. An
// encoder that cannot produce a usable first keyframe is never selected.
fn validate_probe(bytes: &[u8], codec: VideoCodec) -> Result<()> {
    let mut input = Cursor::new(bytes);
    let mut config = None;
    let mut key = None;
    while let Some((kind, payload)) = mp4::read_box(&mut input)? {
        match &kind {
            b"moov" => {
                config = match codec {
                    VideoCodec::Hevc => Some(mp4::hvcc_from_moov(&payload)?),
                    VideoCodec::Av1 => mp4::av1c_from_moov(&payload)?,
                    VideoCodec::H264 => {
                        return Err(MediaError::InvalidConfig("unexpected probe codec".into()));
                    }
                };
            }
            b"moof" if codec == VideoCodec::Av1 => key = Some(mp4::fragment_keyframe(&payload)?),
            b"mdat" if codec == VideoCodec::Hevc => {
                let config = config
                    .as_ref()
                    .ok_or_else(|| MediaError::Codec("missing HEVC probe configuration".into()))?;
                let (_, keyframe) = mp4::hevc_annex_b(&payload, config)?;
                if keyframe && payload.len() <= 16 * 1024 * 1024 {
                    return Ok(());
                }
            }
            b"mdat" if codec == VideoCodec::Av1 => {
                let sequence = mp4::av1_sequence_header(&payload)?;
                if key == Some(true)
                    && (sequence.is_some() || config.is_some())
                    && payload.len() <= 16 * 1024 * 1024
                {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
    Err(MediaError::Codec(
        "probe did not produce a usable keyframe".into(),
    ))
}

fn pipeline(config: &EncoderConfig, codec: VideoCodec, name: &str) -> Result<Pipe> {
    let mut command = base(name);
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
    configure(&mut command, config, name);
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
    Pipe::spawn(command, OutputFormat::FragmentedMp4(codec))
}

pub struct AdvancedEncoder {
    config: EncoderConfig,
    codec: VideoCodec,
    name: &'static str,
    pipe: Pipe,
    last_timestamp: Option<MediaTime>,
}

impl AdvancedEncoder {
    /// Select a hardware encoder only after it encodes at the requested size and rate.
    pub fn hardware(config: EncoderConfig, codec: VideoCodec) -> Result<Self> {
        config.validate()?;
        let output = ffmpeg()
            .args(["-hide_banner", "-encoders"])
            .output()
            .map_err(|e| MediaError::Codec(format!("cannot list FFmpeg encoders: {e}")))?;
        if !output.status.success() {
            return Err(MediaError::Codec("cannot list FFmpeg encoders".into()));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut errors = Vec::new();
        for &name in names(codec) {
            if !listed(&text, name) {
                continue;
            }
            match probe(&config, codec, name) {
                Ok(()) => return Self::open(config, codec, name),
                Err(error) => errors.push(error.to_string()),
            }
        }
        Err(MediaError::Unsupported(format!(
            "no usable {} hardware encoder ({})",
            codec.name(),
            errors.join("; ")
        )))
    }

    /// Explicit software path for codec validation and diagnostic tools.
    pub fn software(config: EncoderConfig, codec: VideoCodec) -> Result<Self> {
        config.validate()?;
        let name = match codec {
            VideoCodec::Hevc => "libx265",
            VideoCodec::Av1 => "libaom-av1",
            VideoCodec::H264 => {
                return Err(MediaError::InvalidConfig("use the H.264 encoder".into()));
            }
        };
        probe(&config, codec, name)?;
        Self::open(config, codec, name)
    }

    fn open(config: EncoderConfig, codec: VideoCodec, name: &'static str) -> Result<Self> {
        let pipe = pipeline(&config, codec, name)?;
        Ok(Self {
            config,
            codec,
            name,
            pipe,
            last_timestamp: None,
        })
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn submit(&mut self, frame: RawFrame) -> Result<()> {
        if frame.size != self.config.input_size
            || frame.pixels.len() != frame.size.bgra_len()?
            || self.last_timestamp.is_some_and(|t| frame.timestamp <= t)
        {
            return Err(MediaError::InvalidConfig(
                "invalid frame or timestamp".into(),
            ));
        }
        self.pipe
            .submit(frame.pixels, frame.sequence, frame.timestamp)?;
        self.last_timestamp = Some(frame.timestamp);
        Ok(())
    }

    /// Single consumer wakeup. Drain available output and acquire a fresh
    /// signal after any operation that might replace the codec process.
    pub fn output_ready(&self) -> Result<std::sync::Arc<tokio::sync::Notify>> {
        let pipe = &self.pipe;
        Ok(pipe.ready.clone())
    }

    pub fn receive(&mut self, timeout: Duration) -> Result<Option<EncodedFrame>> {
        let Some(output) = self.pipe.receive(timeout)? else {
            return Ok(None);
        };
        let record = output
            .avc
            .ok_or_else(|| MediaError::Codec("missing codec configuration".into()))?;
        let config = output.keyframe.then_some(CodecConfig {
            size: self.config.output_size,
            parameter_sets: record.parameter_sets,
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

    /// Recreate the encoder on rate change; the new stream starts with a keyframe.
    pub fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        let mut config = self.config.clone();
        config.bitrate = bitrate;
        config.validate()?;
        let replacement = pipeline(&config, self.codec, self.name)?;
        self.pipe = replacement;
        self.config = config;
        Ok(())
    }

    pub fn finish(&self) {
        self.pipe.finish();
    }
    pub fn is_finished(&self) -> bool {
        self.pipe.finished()
    }
}
