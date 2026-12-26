//! Same-device D3D11 capture to H.264. No CPU pixel transfer is performed.
use super::{
    AGAIN, Context, EOF, Frame, MAX_PENDING, Packet, Pending, check, parameter_sets, rational,
};
use crate::{
    CodecConfig, EncodedFrame, EncoderChoice, EncoderConfig, EncoderKind, GpuFrame, MediaError,
    MediaTime, Rect, Result, gpu::VideoBlitter,
};
use ffmpeg_sys_next as av;
use std::{collections::BTreeMap, ffi::CString, ptr, sync::Arc, time::Instant};
use windows::{
    Win32::Graphics::{Direct3D11::*, Dxgi::Common::*},
    core::Interface,
};

struct Buffer(*mut av::AVBufferRef);
impl Buffer {
    fn new(raw: *mut av::AVBufferRef) -> Result<Self> {
        if raw.is_null() {
            return Err(MediaError::Codec("allocate D3D11 hardware context".into()));
        }
        Ok(Self(raw))
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { av::av_buffer_unref(&mut self.0) }
    }
}

/// Persistent encoder using the capture adapter's D3D11 device. Creation
/// fails if the selected encoder cannot use that adapter and NV12 surfaces.
pub struct NativeGpuEncoder {
    context: Context,
    frame: Frame,
    packet: Packet,
    frames: Buffer,
    blitter: VideoBlitter,
    config: EncoderConfig,
    kind: EncoderKind,
    pending: BTreeMap<i64, Pending>,
    parameter_sets: Arc<[u8]>,
    last_timestamp: Option<MediaTime>,
    force_idr: bool,
    finishing: bool,
    device: ID3D11Device,
}

impl NativeGpuEncoder {
    pub fn new(config: EncoderConfig, device: &ID3D11Device) -> Result<Self> {
        config.validate()?;
        let kinds = match config.choice {
            EncoderChoice::Auto => vec![
                EncoderKind::Amf,
                EncoderKind::MediaFoundation,
                EncoderKind::Nvenc,
            ],
            EncoderChoice::Explicit(kind) => vec![kind],
        };
        let mut errors = Vec::new();
        for kind in kinds {
            match Self::open(config.clone(), kind, device) {
                Ok(encoder) => return Ok(encoder),
                Err(e) => errors.push(format!("{kind}: {e}")),
            }
        }
        Err(MediaError::Codec(format!(
            "no same-device GPU encoder: {}",
            errors.join(", ")
        )))
    }

    fn open(config: EncoderConfig, kind: EncoderKind, device: &ID3D11Device) -> Result<Self> {
        let opts: &[(&str, &str)] = match kind {
            EncoderKind::Nvenc => &[
                ("preset", "p2"),
                ("tune", "ull"),
                ("zerolatency", "1"),
                ("delay", "0"),
                ("rc", "cbr"),
                ("forced-idr", "1"),
            ],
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
            _ => {
                return Err(MediaError::Unsupported(
                    "encoder has no D3D11 input path".into(),
                ));
            }
        };
        let name = CString::new(kind.name()).unwrap();
        let codec = unsafe { av::avcodec_find_encoder_by_name(name.as_ptr()) };
        let context = Context::new(codec)?;
        let hw_device = Buffer::new(unsafe {
            av::av_hwdevice_ctx_alloc(av::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA)
        })?;
        unsafe {
            let device_context = &mut *((*hw_device.0).data as *mut av::AVHWDeviceContext);
            let d3d = &mut *(device_context.hwctx as *mut av::AVD3D11VADeviceContext);
            // FFmpeg takes ownership of this additional COM reference.
            d3d.device = device.clone().into_raw().cast();
            d3d.BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
            check(
                av::av_hwdevice_ctx_init(hw_device.0),
                "initialize capture device for encoder",
            )?;
        }
        let frames = Buffer::new(unsafe { av::av_hwframe_ctx_alloc(hw_device.0) })?;
        let size = config.output_size;
        unsafe {
            let f = &mut *((*frames.0).data as *mut av::AVHWFramesContext);
            f.format = av::AVPixelFormat::AV_PIX_FMT_D3D11;
            f.sw_format = av::AVPixelFormat::AV_PIX_FMT_NV12;
            f.width = size.width as i32;
            f.height = size.height as i32;
            f.initial_pool_size = 0;
            check(
                av::av_hwframe_ctx_init(frames.0),
                "allocate encoder NV12 pool",
            )?;
            let c = &mut *context.0;
            c.width = size.width as i32;
            c.height = size.height as i32;
            c.pix_fmt = av::AVPixelFormat::AV_PIX_FMT_D3D11;
            c.hw_frames_ctx = av::av_buffer_ref(frames.0);
            if c.hw_frames_ctx.is_null() {
                return Err(MediaError::Codec("retain encoder frame pool".into()));
            }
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
            let mut options = ptr::null_mut();
            for (key, value) in opts {
                let key = CString::new(*key).unwrap();
                let value = CString::new(*value).unwrap();
                if let Err(e) = check(
                    av::av_dict_set(&mut options, key.as_ptr(), value.as_ptr(), 0),
                    "set encoder option",
                ) {
                    av::av_dict_free(&mut options);
                    return Err(e);
                }
            }
            let opened = av::avcodec_open2(context.0, codec, &mut options);
            let unused = !options.is_null() && av::av_dict_count(options) > 0;
            av::av_dict_free(&mut options);
            check(opened, "open same-device H.264 encoder")?;
            if unused {
                return Err(MediaError::Unsupported(
                    "encoder rejected a low-latency option".into(),
                ));
            }
        }
        let blitter = VideoBlitter::new(
            device,
            config.input_size,
            size,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_NV12,
            config.fps,
        )?;
        Ok(Self {
            context,
            frame: Frame::new()?,
            packet: Packet::new()?,
            frames,
            blitter,
            config,
            kind,
            pending: BTreeMap::new(),
            parameter_sets: Arc::from([]),
            last_timestamp: None,
            force_idr: false,
            finishing: false,
            device: device.clone(),
        })
    }

    pub fn kind(&self) -> EncoderKind {
        self.kind
    }

    pub fn uses_device(&self, device: &ID3D11Device) -> bool {
        self.device.as_raw() == device.as_raw()
    }

    pub fn submit(&mut self, input: &GpuFrame) -> Result<()> {
        if self.finishing {
            return Err(MediaError::Closed);
        }
        if input.size != self.config.input_size
            || input.timestamp.0 > i64::MAX as u64
            || self.last_timestamp.is_some_and(|t| input.timestamp <= t)
        {
            return Err(MediaError::InvalidConfig(
                "GPU encoder input geometry or timestamp".into(),
            ));
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(MediaError::Backpressure);
        }
        let started = Instant::now();
        unsafe {
            av::av_frame_unref(self.frame.0);
            let allocated = av::av_hwframe_get_buffer(self.frames.0, self.frame.0, 0);
            if allocated == -11 {
                return Err(MediaError::Backpressure);
            }
            check(allocated, "acquire encoder GPU surface")?;
            let f = &mut *self.frame.0;
            let raw = f.data[0].cast();
            let texture = ID3D11Texture2D::from_raw_borrowed(&raw)
                .ok_or_else(|| MediaError::Codec("empty encoder GPU surface".into()))?;
            let slice = f.data[1] as usize as u32;
            let full = |size: crate::Size| Rect {
                x: 0,
                y: 0,
                width: size.width,
                height: size.height,
            };
            self.blitter.blit(
                input.texture(),
                0,
                texture,
                slice,
                full(input.size),
                full(self.config.output_size),
            )?;
            let pts = input.timestamp.0 as i64;
            f.pts = pts;
            f.pict_type = if self.force_idr {
                av::AVPictureType::AV_PICTURE_TYPE_I
            } else {
                av::AVPictureType::AV_PICTURE_TYPE_NONE
            };
            let result = av::avcodec_send_frame(self.context.0, self.frame.0);
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            check(result, "submit GPU encoder frame")?;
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
            check(result, "receive GPU encoded packet")?;
            let p = &*self.packet.0;
            if p.data.is_null() || p.size <= 0 {
                return Err(MediaError::Codec("empty encoded packet".into()));
            }
            let data = std::slice::from_raw_parts(p.data, p.size as usize);
            let (idr, sets) = parameter_sets(data)?;
            if !sets.is_empty() {
                self.parameter_sets = sets.into();
            }
            if idr && self.parameter_sets.is_empty() {
                return Err(MediaError::Codec("IDR has no SPS/PPS".into()));
            }
            let meta = self
                .pending
                .remove(&p.pts)
                .ok_or_else(|| MediaError::Codec("unexpected encoder timestamp".into()))?;
            Ok(Some(EncodedFrame {
                sequence: meta.sequence,
                timestamp: MediaTime(p.pts as u64),
                decode_timestamp: MediaTime(p.pts as u64),
                keyframe: idr,
                data: bytes::Bytes::copy_from_slice(data),
                config: idr.then(|| CodecConfig {
                    size: self.config.output_size,
                    parameter_sets: self.parameter_sets.clone(),
                }),
                encode_latency: meta.started.elapsed(),
            }))
        }
    }

    pub fn request_keyframe(&mut self) {
        self.force_idr = true;
    }

    pub fn finish(&mut self) -> Result<()> {
        if !self.finishing {
            let result = unsafe { av::avcodec_send_frame(self.context.0, ptr::null()) };
            if result == AGAIN {
                return Err(MediaError::Backpressure);
            }
            if result != EOF {
                check(result, "flush GPU encoder")?;
            }
            self.finishing = true;
        }
        Ok(())
    }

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
}
