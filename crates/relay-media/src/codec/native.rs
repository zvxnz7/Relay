//! In-process libavcodec sessions. All FFmpeg allocations are owned by RAII
//! wrappers. A session is used on one thread and never exposes mutable AV data.
use super::{
    CodecConfig, DecodedFrame, DecoderBackend, EncodedFrame, EncoderChoice, EncoderConfig,
    EncoderKind,
};
use crate::{MediaError, MediaTime, RawFrame, Result, Size};
use ffmpeg_sys_next as av;
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString},
    ptr,
    sync::Arc,
    time::Instant,
};
#[cfg(windows)]
mod d3d11;
#[cfg(windows)]
pub use d3d11::NativeGpuEncoder;

const AGAIN: i32 = -11;
const EOF: i32 = -541478725;
const MAX_PENDING: usize = 8;

/// Report codecs present in the linked library. Driver availability still
/// requires opening the encoder with the intended device and configuration.
pub fn native_encoder_capabilities() -> Vec<super::EncoderInfo> {
    [
        EncoderKind::Nvenc,
        EncoderKind::Amf,
        EncoderKind::MediaFoundation,
        EncoderKind::Qsv,
        EncoderKind::Vaapi,
        EncoderKind::X264,
    ]
    .into_iter()
    .map(|kind| {
        let name = CString::new(kind.name()).unwrap();
        let compiled = unsafe { !av::avcodec_find_encoder_by_name(name.as_ptr()).is_null() };
        super::EncoderInfo { kind, compiled }
    })
    .collect()
}

fn error(code: i32, operation: &str) -> MediaError {
    let mut buffer = [0i8; 128];
    unsafe {
        av::av_strerror(code, buffer.as_mut_ptr(), buffer.len());
    }
    let detail = unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy();
    MediaError::Codec(format!("{operation}: {detail}"))
}

fn check(code: i32, operation: &str) -> Result<()> {
    if code < 0 {
        Err(error(code, operation))
    } else {
        Ok(())
    }
}

struct Context(*mut av::AVCodecContext);
impl Context {
    fn new(codec: *const av::AVCodec) -> Result<Self> {
        if codec.is_null() {
            return Err(MediaError::Unsupported(
                "codec is unavailable in this FFmpeg build".into(),
            ));
        }
        let context = unsafe { av::avcodec_alloc_context3(codec) };
        if context.is_null() {
            return Err(MediaError::Codec("allocate codec context".into()));
        }
        Ok(Self(context))
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        unsafe { av::avcodec_free_context(&mut self.0) }
    }
}

struct Frame(*mut av::AVFrame);
impl Frame {
    fn new() -> Result<Self> {
        let frame = unsafe { av::av_frame_alloc() };
        if frame.is_null() {
            return Err(MediaError::Codec("allocate video frame".into()));
        }
        Ok(Self(frame))
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { av::av_frame_free(&mut self.0) }
    }
}

struct Packet(*mut av::AVPacket);
impl Packet {
    fn new() -> Result<Self> {
        let packet = unsafe { av::av_packet_alloc() };
        if packet.is_null() {
            return Err(MediaError::Codec("allocate packet".into()));
        }
        Ok(Self(packet))
    }
}
impl Drop for Packet {
    fn drop(&mut self) {
        unsafe { av::av_packet_free(&mut self.0) }
    }
}

struct Scale(*mut av::SwsContext);
impl Drop for Scale {
    fn drop(&mut self) {
        unsafe { av::sws_freeContext(self.0) }
    }
}

#[derive(Clone, Copy)]
struct Pending {
    sequence: u64,
    started: Instant,
}

fn rational(num: i32, den: i32) -> av::AVRational {
    av::AVRational { num, den }
}

fn scaler(
    input: Size,
    source: av::AVPixelFormat,
    output: Size,
    dest: av::AVPixelFormat,
) -> Result<Scale> {
    let scale = unsafe {
        av::sws_getContext(
            input.width as i32,
            input.height as i32,
            source,
            output.width as i32,
            output.height as i32,
            dest,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
    };
    if scale.is_null() {
        return Err(MediaError::Codec("create pixel converter".into()));
    }
    let scale = Scale(scale);
    unsafe {
        let coeff = av::sws_getCoefficients(av::SWS_CS_ITU709);
        let source_full = i32::from(source == av::AVPixelFormat::AV_PIX_FMT_BGRA);
        let dest_full = i32::from(dest == av::AVPixelFormat::AV_PIX_FMT_BGRA);
        check(
            av::sws_setColorspaceDetails(
                scale.0,
                coeff,
                source_full,
                coeff,
                dest_full,
                0,
                1 << 16,
                1 << 16,
            ),
            "set BT.709 conversion",
        )?;
    }
    Ok(scale)
}

// H.264 encoders emit Annex B when global headers are disabled. Keep only the
// SPS/PPS in the configuration, even when SEI or slice NALs share the packet.
fn parameter_sets(data: &[u8]) -> Result<(bool, Vec<u8>)> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        let prefix = if data.get(i..i + 4) == Some(&[0, 0, 0, 1]) {
            4
        } else if data.get(i..i + 3) == Some(&[0, 0, 1]) {
            3
        } else {
            0
        };
        if prefix != 0 {
            starts.push((i, i + prefix));
            i += prefix;
        } else {
            i += 1;
        }
    }
    if starts.is_empty() {
        return Err(MediaError::Codec(
            "encoder did not produce Annex B H.264".into(),
        ));
    }
    let mut idr = false;
    let mut sps = false;
    let mut pps = false;
    let mut sets = Vec::new();
    for (n, &(start, payload)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |p| p.0);
        let Some(byte) = data.get(payload).filter(|_| payload < end) else {
            continue;
        };
        match byte & 31 {
            5 => idr = true,
            7 | 8 => {
                sps |= byte & 31 == 7;
                pps |= byte & 31 == 8;
                sets.extend_from_slice(&data[start..end]);
            }
            _ => {}
        }
    }
    if !sps || !pps {
        sets.clear();
    }
    Ok((idr, sets))
}

/// Persistent in-process H.264 encoder. Drain after each submission. A full
/// codec returns Backpressure, allowing the caller to drain without losing data.
pub struct NativeEncoder {
    context: Context,
    frame: Frame,
    packet: Packet,
    scale: Scale,
    config: EncoderConfig,
    kind: EncoderKind,
    pending: BTreeMap<i64, Pending>,
    parameter_sets: Arc<[u8]>,
    force_idr: bool,
    last_timestamp: Option<MediaTime>,
    finishing: bool,
}

impl NativeEncoder {
    pub fn new(config: EncoderConfig) -> Result<Self> {
        config.validate()?;
        let candidates = match config.choice {
            EncoderChoice::Explicit(kind) => vec![kind],
            EncoderChoice::Auto if cfg!(windows) => vec![
                EncoderKind::Nvenc,
                EncoderKind::Amf,
                EncoderKind::MediaFoundation,
                EncoderKind::Qsv,
                EncoderKind::X264,
                EncoderKind::OpenH264,
            ],
            EncoderChoice::Auto => vec![EncoderKind::X264, EncoderKind::OpenH264],
        };
        let mut errors = Vec::new();
        for kind in candidates {
            match Self::open(config.clone(), kind) {
                Ok(encoder) => return Ok(encoder),
                Err(e) => errors.push(format!("{kind}: {e}")),
            }
        }
        Err(MediaError::Codec(format!(
            "no native encoder: {}",
            errors.join(", ")
        )))
    }

    fn open(config: EncoderConfig, kind: EncoderKind) -> Result<Self> {
        if kind == EncoderKind::Vaapi {
            return Err(MediaError::Unsupported(
                "native VA-API encoding requires a hardware frame context".into(),
            ));
        }
        let name = CString::new(kind.name()).expect("static encoder name");
        let codec = unsafe { av::avcodec_find_encoder_by_name(name.as_ptr()) };
        let context = Context::new(codec)?;
        let format = if matches!(kind, EncoderKind::X264 | EncoderKind::OpenH264) {
            av::AVPixelFormat::AV_PIX_FMT_YUV420P
        } else {
            av::AVPixelFormat::AV_PIX_FMT_NV12
        };
        let size = config.output_size;
        unsafe {
            let c = &mut *context.0;
            c.width = size.width as i32;
            c.height = size.height as i32;
            c.pix_fmt = format;
            c.time_base = rational(1, 1_000_000);
            c.framerate = rational(config.fps as i32, 1);
            c.bit_rate = i64::from(config.bitrate);
            c.rc_max_rate = i64::from(config.bitrate);
            c.rc_buffer_size = (config.bitrate / 4) as i32;
            c.gop_size = (config.fps * 2) as i32;
            c.max_b_frames = 0;
            c.thread_count = 1;
            c.flags |= av::AV_CODEC_FLAG_LOW_DELAY as i32;
            c.color_range = av::AVColorRange::AVCOL_RANGE_MPEG;
            c.color_primaries = av::AVColorPrimaries::AVCOL_PRI_BT709;
            c.color_trc = av::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            c.colorspace = av::AVColorSpace::AVCOL_SPC_BT709;
        }
        let mut options = ptr::null_mut();
        let opts: &[(&str, &str)] = match kind {
            EncoderKind::Nvenc => &[
                ("preset", "p2"),
                ("tune", "ull"),
                ("zerolatency", "1"),
                ("delay", "0"),
                ("rc", "cbr"),
                ("forced-idr", "1"),
            ],
            EncoderKind::X264 => &[
                ("preset", "ultrafast"),
                ("tune", "zerolatency"),
                ("forced-idr", "1"),
                ("x264-params", "repeat-headers=1:annexb=1"),
            ],
            EncoderKind::OpenH264 => &[("profile", "578"), ("rc_mode", "bitrate")],
            EncoderKind::Amf => &[
                ("usage", "ultralowlatency"),
                ("quality", "speed"),
                ("forced_idr", "1"),
            ],
            EncoderKind::MediaFoundation => &[
                ("hw_encoding", "1"),
                ("scenario", "display_remoting"),
                ("rate_control", "cbr"),
            ],
            EncoderKind::Qsv => &[
                ("preset", "veryfast"),
                ("async_depth", "1"),
                ("look_ahead", "0"),
            ],
            EncoderKind::Vaapi => unreachable!(),
        };
        for (key, value) in opts {
            let key = CString::new(*key).unwrap();
            let value = CString::new(*value).unwrap();
            let status = unsafe { av::av_dict_set(&mut options, key.as_ptr(), value.as_ptr(), 0) };
            if status < 0 {
                unsafe { av::av_dict_free(&mut options) };
                return Err(error(status, "set encoder option"));
            }
        }
        let opened = unsafe { av::avcodec_open2(context.0, codec, &mut options) };
        let unused = !options.is_null() && unsafe { av::av_dict_count(options) } > 0;
        unsafe {
            av::av_dict_free(&mut options);
        }
        check(opened, "open H.264 encoder")?;
        if unused {
            return Err(MediaError::Unsupported(
                "encoder rejected a low-latency option".into(),
            ));
        }
        let frame = Frame::new()?;
        unsafe {
            (*frame.0).format = format as i32;
            (*frame.0).width = size.width as i32;
            (*frame.0).height = size.height as i32;
            check(
                av::av_frame_get_buffer(frame.0, 32),
                "allocate encoder frame",
            )?;
        }
        let scale = scaler(
            config.input_size,
            av::AVPixelFormat::AV_PIX_FMT_BGRA,
            size,
            format,
        )?;
        Ok(Self {
            context,
            frame,
            packet: Packet::new()?,
            scale,
            config,
            kind,
            pending: BTreeMap::new(),
            parameter_sets: Arc::from([]),
            force_idr: false,
            last_timestamp: None,
            finishing: false,
        })
    }

    pub fn kind(&self) -> EncoderKind {
        self.kind
    }
    pub fn config(&self) -> &EncoderConfig {
        &self.config
    }

    pub fn submit(&mut self, input: &RawFrame) -> Result<()> {
        if self.finishing {
            return Err(MediaError::Closed);
        }
        if input.size != self.config.input_size || input.pixels.len() != input.size.bgra_len()? {
            return Err(MediaError::InvalidConfig(
                "encoder input geometry mismatch".into(),
            ));
        }
        if self.last_timestamp.is_some_and(|t| input.timestamp <= t)
            || input.timestamp.0 > i64::MAX as u64
        {
            return Err(MediaError::InvalidConfig(
                "encoder timestamps must increase".into(),
            ));
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(MediaError::Backpressure);
        }
        let pts = input.timestamp.0 as i64;
        let started = Instant::now();
        unsafe {
            check(
                av::av_frame_make_writable(self.frame.0),
                "make encoder frame writable",
            )?;
            let source = [input.pixels.as_ptr(), ptr::null(), ptr::null(), ptr::null()];
            let stride = [input.size.width as i32 * 4, 0, 0, 0];
            let frame = &mut *self.frame.0;
            let rows = av::sws_scale(
                self.scale.0,
                source.as_ptr(),
                stride.as_ptr(),
                0,
                input.size.height as i32,
                frame.data.as_ptr(),
                frame.linesize.as_ptr(),
            );
            if rows != self.config.output_size.height as i32 {
                return Err(MediaError::Codec("incomplete pixel conversion".into()));
            }
            frame.pts = pts;
            frame.pict_type = if self.force_idr {
                av::AVPictureType::AV_PICTURE_TYPE_I
            } else {
                av::AVPictureType::AV_PICTURE_TYPE_NONE
            };
            let result = av::avcodec_send_frame(self.context.0, self.frame.0);
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            check(result, "send encoder frame")?;
            self.pending.insert(
                pts,
                Pending {
                    sequence: input.sequence,
                    started,
                },
            );
        }
        self.last_timestamp = Some(input.timestamp);
        self.force_idr = false;
        Ok(())
    }

    pub fn receive(&mut self) -> Result<Option<EncodedFrame>> {
        unsafe {
            av::av_packet_unref(self.packet.0);
            let result = av::avcodec_receive_packet(self.context.0, self.packet.0);
            if result == AGAIN || result == EOF {
                return Ok(None);
            }
            check(result, "receive encoded packet")?;
            let packet = &*self.packet.0;
            if packet.data.is_null() || packet.size <= 0 {
                return Err(MediaError::Codec("empty encoded packet".into()));
            }
            let data = std::slice::from_raw_parts(packet.data, packet.size as usize);
            let (idr, sets) = parameter_sets(data)?;
            if !sets.is_empty() {
                self.parameter_sets = sets.into();
            }
            if idr && self.parameter_sets.is_empty() {
                return Err(MediaError::Codec("IDR has no SPS/PPS".into()));
            }
            let meta = self
                .pending
                .remove(&packet.pts)
                .ok_or_else(|| MediaError::Codec("unexpected encoder timestamp".into()))?;
            let data = bytes::Bytes::copy_from_slice(data);
            Ok(Some(EncodedFrame {
                sequence: meta.sequence,
                timestamp: MediaTime(packet.pts as u64),
                decode_timestamp: MediaTime(packet.pts as u64),
                keyframe: idr,
                data,
                config: idr.then(|| CodecConfig {
                    size: self.config.output_size,
                    parameter_sets: self.parameter_sets.clone(),
                }),
                encode_latency: meta.started.elapsed(),
            }))
        }
    }

    /// Force the next submitted picture to be an IDR without reopening the codec.
    pub fn request_keyframe(&mut self) {
        self.force_idr = true;
    }

    /// NVENC supports runtime bitrate reconfiguration. Other backends require
    /// explicit reconfiguration until their driver behavior is verified.
    pub fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        let mut config = self.config.clone();
        config.bitrate = bitrate;
        config.validate()?;
        if self.kind != EncoderKind::Nvenc {
            return Err(MediaError::Unsupported(
                "runtime bitrate update is only enabled for NVENC".into(),
            ));
        }
        unsafe {
            (*self.context.0).bit_rate = i64::from(bitrate);
            (*self.context.0).rc_max_rate = i64::from(bitrate);
            (*self.context.0).rc_buffer_size = (bitrate / 4) as i32;
        }
        self.config = config;
        Ok(())
    }

    /// Resolution changes replace the codec after validating the new session.
    pub fn reconfigure(&mut self, config: EncoderConfig) -> Result<()> {
        let mut replacement = Self::new(config)?;
        replacement.last_timestamp = self.last_timestamp;
        *self = replacement;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        if !self.finishing {
            let result = unsafe { av::avcodec_send_frame(self.context.0, ptr::null()) };
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            if result != EOF {
                check(result, "flush encoder")?;
            }
            self.finishing = true;
        }
        Ok(())
    }
}

/// A decoded frame, either CPU BGRA or a retained D3D11 surface.
pub enum NativeDecodedFrame {
    Cpu(DecodedFrame),
    #[cfg(windows)]
    D3d11(D3d11Frame),
}

#[cfg(windows)]
pub struct D3d11Frame {
    frame: Frame,
    texture: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    pub size: Size,
    pub sequence: u64,
    pub timestamp: MediaTime,
    pub decode_latency: std::time::Duration,
}

#[cfg(windows)]
impl D3d11Frame {
    /// The texture pointer and array slice remain valid while this frame lives.
    /// A consumer retaining the texture must take its own COM reference.
    pub fn texture(&self) -> (&windows::Win32::Graphics::Direct3D11::ID3D11Texture2D, u32) {
        (&self.texture, unsafe {
            (*self.frame.0).data[1] as usize as u32
        })
    }
}

unsafe extern "C" fn hardware_format(
    _: *mut av::AVCodecContext,
    formats: *const av::AVPixelFormat,
) -> av::AVPixelFormat {
    let wanted = if cfg!(windows) {
        av::AVPixelFormat::AV_PIX_FMT_D3D11
    } else {
        av::AVPixelFormat::AV_PIX_FMT_VAAPI
    };
    let mut i = 0;
    unsafe {
        while *formats.add(i) != av::AVPixelFormat::AV_PIX_FMT_NONE {
            if *formats.add(i) == wanted {
                return wanted;
            }
            i += 1;
        }
    }
    av::AVPixelFormat::AV_PIX_FMT_NONE
}

/// Persistent decoder. Hardware D3D11 frames can be presented without a
/// readback. Software and VA-API outputs are converted to BGRA for portability.
pub struct NativeDecoder {
    context: Context,
    packet: Packet,
    config: CodecConfig,
    backend: DecoderBackend,
    pending: BTreeMap<i64, Pending>,
    scale: Option<(Size, av::AVPixelFormat, Scale)>,
    needs_idr: bool,
    finishing: bool,
    last_timestamp: Option<MediaTime>,
}

impl NativeDecoder {
    pub fn new(config: CodecConfig, backend: DecoderBackend) -> Result<Self> {
        config.size.bgra_len()?;
        if config.parameter_sets.is_empty() || config.parameter_sets.len() > 65_536 {
            return Err(MediaError::InvalidConfig(
                "invalid H.264 parameter sets".into(),
            ));
        }
        let selected = match backend {
            DecoderBackend::Auto if cfg!(windows) => DecoderBackend::D3d11va,
            DecoderBackend::Auto if cfg!(target_os = "linux") => DecoderBackend::Vaapi,
            DecoderBackend::Auto => DecoderBackend::Software,
            other => other,
        };
        match Self::open(config.clone(), selected) {
            Ok(decoder) => Ok(decoder),
            Err(_) if backend == DecoderBackend::Auto => {
                Self::open(config, DecoderBackend::Software)
            }
            Err(e) => Err(e),
        }
    }

    fn open(config: CodecConfig, backend: DecoderBackend) -> Result<Self> {
        let codec = unsafe { av::avcodec_find_decoder(av::AVCodecID::AV_CODEC_ID_H264) };
        let context = Context::new(codec)?;
        unsafe {
            let c = &mut *context.0;
            c.thread_count = 1;
            c.flags |= av::AV_CODEC_FLAG_LOW_DELAY as i32;
            c.pkt_timebase = rational(1, 1_000_000);
            // FFmpeg may align its internal image width beyond macroblock size.
            // Bound allocation with room for decoder stride and coded padding.
            let coded_width = (config.size.width + 127) & !127;
            let coded_height = (config.size.height + 63) & !63;
            c.max_pixels = i64::from(coded_width) * i64::from(coded_height);
            if backend != DecoderBackend::Software {
                let device = match backend {
                    DecoderBackend::D3d11va if cfg!(windows) => {
                        av::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA
                    }
                    DecoderBackend::Vaapi if cfg!(target_os = "linux") => {
                        av::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI
                    }
                    _ => {
                        return Err(MediaError::Unsupported(
                            "hardware decoder is unavailable on this platform".into(),
                        ));
                    }
                };
                check(
                    av::av_hwdevice_ctx_create(
                        &mut c.hw_device_ctx,
                        device,
                        ptr::null(),
                        ptr::null_mut(),
                        0,
                    ),
                    "create decoder hardware device",
                )?;
                c.get_format = Some(hardware_format);
            }
            check(
                av::avcodec_open2(context.0, codec, ptr::null_mut()),
                "open H.264 decoder",
            )?;
        }
        Ok(Self {
            context,
            packet: Packet::new()?,
            config,
            backend,
            pending: BTreeMap::new(),
            scale: None,
            needs_idr: true,
            finishing: false,
            last_timestamp: None,
        })
    }

    pub fn submit(&mut self, frame: &EncodedFrame) -> Result<()> {
        if self.finishing {
            return Err(MediaError::Closed);
        }
        if frame.decode_timestamp != frame.timestamp || frame.timestamp.0 > i64::MAX as u64 {
            return Err(MediaError::Unsupported(
                "reordered or invalid timestamps".into(),
            ));
        }
        if self.last_timestamp.is_some_and(|t| frame.timestamp <= t) {
            return Err(MediaError::InvalidConfig(
                "decoder timestamps must increase".into(),
            ));
        }
        if frame.data.is_empty() || frame.data.len() > 32 * 1024 * 1024 {
            return Err(MediaError::InvalidConfig(
                "invalid H.264 access unit size".into(),
            ));
        }
        if let Some(config) = &frame.config
            && config != &self.config
        {
            if !frame.keyframe {
                return Err(MediaError::InvalidConfig(
                    "resolution change requires IDR".into(),
                ));
            }
            self.reset(config.clone())?;
        }
        if self.needs_idr && !frame.keyframe {
            return Err(MediaError::InvalidConfig("decoder requires an IDR".into()));
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(MediaError::Backpressure);
        }
        let prefix = if self.needs_idr {
            self.config.parameter_sets.as_ref()
        } else {
            &[]
        };
        unsafe {
            av::av_packet_unref(self.packet.0);
            check(
                av::av_new_packet(self.packet.0, (prefix.len() + frame.data.len()) as i32),
                "allocate H.264 packet",
            )?;
            let packet = &mut *self.packet.0;
            ptr::copy_nonoverlapping(prefix.as_ptr(), packet.data, prefix.len());
            ptr::copy_nonoverlapping(
                frame.data.as_ptr(),
                packet.data.add(prefix.len()),
                frame.data.len(),
            );
            packet.pts = frame.timestamp.0 as i64;
            packet.dts = packet.pts;
            if frame.keyframe {
                packet.flags |= av::AV_PKT_FLAG_KEY;
            }
            let started = Instant::now();
            let result = av::avcodec_send_packet(self.context.0, self.packet.0);
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            if result < 0 {
                self.discontinuity();
                return Err(error(result, "send decoder packet"));
            }
            self.pending.insert(
                packet.pts,
                Pending {
                    sequence: frame.sequence,
                    started,
                },
            );
        }
        self.needs_idr = false;
        self.last_timestamp = Some(frame.timestamp);
        Ok(())
    }

    pub fn receive(&mut self) -> Result<Option<NativeDecodedFrame>> {
        let frame = Frame::new()?;
        let result = unsafe { av::avcodec_receive_frame(self.context.0, frame.0) };
        if result == AGAIN || result == EOF {
            return Ok(None);
        }
        if result < 0 {
            self.discontinuity();
            return Err(error(result, "receive decoded frame"));
        }
        let f = unsafe { &*frame.0 };
        let size = Size::new(f.width as u32, f.height as u32)?;
        if size != self.config.size {
            self.discontinuity();
            return Err(MediaError::InvalidConfig(
                "decoded size differs from stream configuration".into(),
            ));
        }
        let pts = f.pts;
        let meta = self
            .pending
            .remove(&pts)
            .ok_or_else(|| MediaError::Codec("unexpected decoder timestamp".into()))?;
        #[cfg(windows)]
        if f.format == av::AVPixelFormat::AV_PIX_FMT_D3D11 as i32 {
            use windows::{Win32::Graphics::Direct3D11::ID3D11Texture2D, core::Interface};
            let raw = f.data[0].cast();
            let texture = unsafe { ID3D11Texture2D::from_raw_borrowed(&raw) }
                .ok_or_else(|| MediaError::Codec("decoder returned an empty D3D11 texture".into()))?
                .clone();
            return Ok(Some(NativeDecodedFrame::D3d11(D3d11Frame {
                frame,
                texture,
                size,
                sequence: meta.sequence,
                timestamp: MediaTime(pts as u64),
                decode_latency: meta.started.elapsed(),
            })));
        }
        let mut transferred = None;
        if f.format == av::AVPixelFormat::AV_PIX_FMT_VAAPI as i32 {
            let cpu = Frame::new()?;
            unsafe {
                check(
                    av::av_hwframe_transfer_data(cpu.0, frame.0, 0),
                    "download VA-API frame",
                )?;
            }
            transferred = Some(cpu);
        }
        let source = unsafe { &*transferred.as_ref().map_or(frame.0, |f| f.0) };
        let format = match source.format {
            x if x == av::AVPixelFormat::AV_PIX_FMT_YUV420P as i32 => {
                av::AVPixelFormat::AV_PIX_FMT_YUV420P
            }
            x if x == av::AVPixelFormat::AV_PIX_FMT_YUVJ420P as i32 => {
                av::AVPixelFormat::AV_PIX_FMT_YUVJ420P
            }
            x if x == av::AVPixelFormat::AV_PIX_FMT_NV12 as i32 => {
                av::AVPixelFormat::AV_PIX_FMT_NV12
            }
            x if x == av::AVPixelFormat::AV_PIX_FMT_BGRA as i32 => {
                av::AVPixelFormat::AV_PIX_FMT_BGRA
            }
            _ => {
                return Err(MediaError::Unsupported(format!(
                    "decoded pixel format {}",
                    source.format
                )));
            }
        };
        if self
            .scale
            .as_ref()
            .is_none_or(|(s, f, _)| *s != size || *f != format)
        {
            self.scale = Some((
                size,
                format,
                scaler(size, format, size, av::AVPixelFormat::AV_PIX_FMT_BGRA)?,
            ));
        }
        let mut pixels = vec![0u8; size.bgra_len()?];
        let dest = [
            pixels.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        ];
        let stride = [size.width as i32 * 4, 0, 0, 0];
        let rows = unsafe {
            av::sws_scale(
                self.scale.as_ref().unwrap().2.0,
                source.data.as_ptr().cast(),
                source.linesize.as_ptr(),
                0,
                size.height as i32,
                dest.as_ptr(),
                stride.as_ptr(),
            )
        };
        if rows != size.height as i32 {
            return Err(MediaError::Codec("incomplete decoded conversion".into()));
        }
        Ok(Some(NativeDecodedFrame::Cpu(DecodedFrame {
            frame: RawFrame::new(size, meta.sequence, MediaTime(pts as u64), pixels)?,
            decode_latency: meta.started.elapsed(),
        })))
    }

    /// Drop all references after loss. Resume with a complete IDR.
    pub fn discontinuity(&mut self) {
        unsafe {
            av::avcodec_flush_buffers(self.context.0);
        }
        self.pending.clear();
        self.needs_idr = true;
        self.finishing = false;
    }

    /// Signal end of stream, then call receive until it returns None.
    pub fn finish(&mut self) -> Result<()> {
        if !self.finishing {
            let result = unsafe { av::avcodec_send_packet(self.context.0, ptr::null()) };
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            if result != EOF {
                check(result, "flush decoder")?;
            }
            self.finishing = true;
        }
        Ok(())
    }

    pub fn reset(&mut self, config: CodecConfig) -> Result<()> {
        *self = Self::new(config, self.backend)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_parameter_sets_and_rejects_non_annex_b() {
        let (idr, sets) =
            parameter_sets(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 1, 0x65, 3]).unwrap();
        assert!(idr);
        assert_eq!(sets, [0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2]);
        assert!(parameter_sets(&[1, 2, 3]).is_err());
    }
}
