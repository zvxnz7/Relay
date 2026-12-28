use super::{
    CaptureRateLimiter, CaptureSession, CaptureStatistics, DeferredFrame, Display, DisplayId,
    can_reuse_pixels, rotate_bgra,
};
use crate::{
    Cursor, CursorShape, CursorShapeKind, MediaError, MediaTime, RawFrame, Rect, Result, Size,
};
use ::windows::{
    Win32::{
        Foundation::{HMODULE, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW},
        },
        System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    },
    core::{Interface, PCWSTR},
};
use bytes::Bytes;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn capture_error(context: &str, error: impl std::fmt::Display) -> MediaError {
    MediaError::Capture(format!("{context}: {error}"))
}

fn wide_string(chars: &[u16]) -> String {
    String::from_utf16_lossy(&chars[..chars.iter().position(|&c| c == 0).unwrap_or(chars.len())])
}

struct Output {
    display: Display,
    adapter: IDXGIAdapter1,
    output: IDXGIOutput,
    rotation: u8,
}

fn outputs() -> Result<Vec<Output>> {
    // Enumerate each adapter independently. Duplication must use a device on the owning adapter.
    unsafe {
        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| capture_error("create DXGI factory", e))?;
        let mut result = Vec::new();
        for ai in 0.. {
            let adapter = match factory.EnumAdapters1(ai) {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(capture_error("enumerate adapters", e)),
            };
            let desc = adapter
                .GetDesc1()
                .map_err(|e| capture_error("read adapter description", e))?;
            for oi in 0.. {
                let output = match adapter.EnumOutputs(oi) {
                    Ok(o) => o,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(capture_error("enumerate outputs", e)),
                };
                let info = output
                    .GetDesc()
                    .map_err(|e| capture_error("read output description", e))?;
                if !info.AttachedToDesktop.as_bool() {
                    continue;
                }
                let name = wide_string(&info.DeviceName);
                let r = info.DesktopCoordinates;
                let width = (r.right - r.left).max(0) as u32;
                let height = (r.bottom - r.top).max(0) as u32;
                if width == 0 || height == 0 {
                    continue;
                }
                let mut mode = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                let refresh_hz = if EnumDisplaySettingsW(
                    PCWSTR(info.DeviceName.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
                .as_bool()
                    && mode.dmDisplayFrequency > 1
                {
                    Some(f64::from(mode.dmDisplayFrequency))
                } else {
                    None
                };
                let rotation = match info.Rotation {
                    DXGI_MODE_ROTATION_ROTATE90 => 1,
                    DXGI_MODE_ROTATION_ROTATE180 => 2,
                    DXGI_MODE_ROTATION_ROTATE270 => 3,
                    _ => 0,
                };
                let id = DisplayId(format!(
                    "dxgi:{:08x}:{:08x}:{name}",
                    desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
                ));
                result.push(Output {
                    display: Display {
                        id,
                        name,
                        size: Size { width, height },
                        bounds: Rect {
                            x: r.left,
                            y: r.top,
                            width,
                            height,
                        },
                        refresh_hz,
                        adapter: wide_string(&desc.Description),
                    },
                    adapter: adapter.clone(),
                    output,
                    rotation,
                });
            }
        }
        Ok(result)
    }
}

pub(super) fn enumerate() -> Result<Vec<Display>> {
    Ok(outputs()?.into_iter().map(|o| o.display).collect())
}

struct Duplication {
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: Option<(D3D11_TEXTURE2D_DESC, ID3D11Texture2D)>,
    rotation: u8,
    cursor: Option<Cursor>,
    last_pixels: Option<(Size, Bytes)>,
    deferred: DeferredFrame<AcquiredFrame>,
    frame_held: bool,
    last_protected: bool,
}

/// DXGI permits only one acquired frame at a time. Its resource and metadata
/// remain valid until ReleaseFrame, including while it waits for a pacing slot.
struct AcquiredFrame {
    info: DXGI_OUTDUPL_FRAME_INFO,
    resource: Option<IDXGIResource>,
}

struct Surface {
    size: Size,
    pixels: Bytes,
    cursor: Option<Cursor>,
    dirty: Vec<Rect>,
    latency: Duration,
    present_time: i64,
    accumulated: u32,
    protected: bool,
}

impl Duplication {
    fn open(id: &DisplayId) -> Result<Self> {
        let output = outputs()?
            .into_iter()
            .find(|o| &o.display.id == id)
            .ok_or_else(|| {
                MediaError::Capture(format!("display {} is no longer attached", id.0))
            })?;
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &output.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| capture_error("create D3D11 device on display adapter", e))?;
            let device =
                device.ok_or_else(|| MediaError::Capture("D3D11 returned no device".into()))?;
            let context = context
                .ok_or_else(|| MediaError::Capture("D3D11 returned no immediate context".into()))?;
            let rotation = output.rotation;
            let output: IDXGIOutput1 = output
                .output
                .cast()
                .map_err(|e| capture_error("query IDXGIOutput1", e))?;
            let duplication = output.DuplicateOutput(&device).map_err(|e| {
                capture_error("duplicate display (interactive desktop required)", e)
            })?;
            Ok(Self {
                _device: device,
                context,
                duplication,
                staging: None,
                rotation,
                cursor: None,
                last_pixels: None,
                deferred: DeferredFrame::new(),
                frame_held: false,
                last_protected: false,
            })
        }
    }

    /// Acquire at most one frame. A paced frame remains acquired until it can
    /// be delivered, so an idle desktop cannot strand its final update.
    fn acquire_frame(
        &mut self,
        timeout: Duration,
        limiter: &mut Option<CaptureRateLimiter>,
        stats: &mut CaptureStatistics,
        frequency: i64,
    ) -> Result<Option<AcquiredFrame>> {
        if self.deferred.is_pending() {
            let mut now = 0;
            unsafe { QueryPerformanceCounter(&mut now) }
                .map_err(|e| capture_error("query deferred capture clock", e))?;
            let wait = self
                .deferred
                .wait(limiter.as_ref(), qpc_micros(now, frequency));
            if !wait.is_zero() && !timeout.is_zero() {
                std::thread::sleep(wait.min(timeout));
                unsafe { QueryPerformanceCounter(&mut now) }
                    .map_err(|e| capture_error("query deferred capture clock", e))?;
            }
            return Ok(self.deferred.take_due(limiter, qpc_micros(now, frequency)));
        }
        if self.frame_held {
            return Err(MediaError::Capture(
                "a desktop frame is already acquired".into(),
            ));
        }
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        let ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        match unsafe {
            self.duplication
                .AcquireNextFrame(ms, &mut info, &mut resource)
        } {
            Ok(()) => self.frame_held = true,
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) => return Err(capture_error("acquire desktop frame", e)),
        }
        stats.updates += 1;
        let frame = AcquiredFrame { info, resource };
        match accept_update(info, limiter, frequency) {
            Ok(true) => Ok(Some(frame)),
            Ok(false) => {
                stats.rate_limited += 1;
                self.deferred.hold(frame);
                Ok(None)
            }
            Err(error) => {
                // Even a clock failure must release the native acquisition.
                let _ = self.release_frame();
                Err(error)
            }
        }
    }

    fn release_frame(&mut self) -> Result<()> {
        if !self.frame_held {
            return Err(MediaError::Capture("no desktop frame is acquired".into()));
        }
        self.frame_held = false;
        unsafe { self.duplication.ReleaseFrame() }
            .map_err(|e| capture_error("release desktop frame", e))
    }

    fn read(
        &mut self,
        timeout: Duration,
        limiter: &mut Option<CaptureRateLimiter>,
        stats: &mut CaptureStatistics,
        frequency: i64,
    ) -> Result<Option<Surface>> {
        let Some(frame) = self.acquire_frame(timeout, limiter, stats, frequency)? else {
            return Ok(None);
        };
        // Release even when texture copy or metadata extraction fails.
        let acquired = Instant::now();
        let result = unsafe { self.copy_frame(frame.info, frame.resource) }.map(|mut frame| {
            frame.latency = acquired.elapsed();
            frame
        });
        let release = self.release_frame();
        match (result, release) {
            (Err(e), _) | (_, Err(e)) => Err(e),
            (Ok(frame), Ok(())) => Ok(Some(frame)),
        }
    }

    fn metadata(&mut self, info: DXGI_OUTDUPL_FRAME_INFO) -> Result<(Option<Cursor>, Vec<Rect>)> {
        unsafe {
            if info.LastMouseUpdateTime != 0 {
                let shape = if info.PointerShapeBufferSize > 0 {
                    let mut bytes = vec![0u8; info.PointerShapeBufferSize as usize];
                    let mut required = 0;
                    let mut shape_info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
                    self.duplication
                        .GetFramePointerShape(
                            bytes.len() as u32,
                            bytes.as_mut_ptr().cast(),
                            &mut required,
                            &mut shape_info,
                        )
                        .map_err(|e| capture_error("read cursor shape", e))?;
                    bytes.truncate(required as usize);
                    let kind = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(shape_info.Type as i32) {
                        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => CursorShapeKind::Color,
                        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => {
                            CursorShapeKind::MaskedColor
                        }
                        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => CursorShapeKind::Monochrome,
                        _ => return Err(MediaError::Capture("unknown DXGI cursor format".into())),
                    };
                    let height = if kind == CursorShapeKind::Monochrome {
                        shape_info.Height / 2
                    } else {
                        shape_info.Height
                    };
                    Some(Arc::new(CursorShape {
                        kind,
                        size: Size {
                            width: shape_info.Width,
                            height,
                        },
                        pitch: shape_info.Pitch as usize,
                        hotspot: (
                            shape_info.HotSpot.x.max(0) as u32,
                            shape_info.HotSpot.y.max(0) as u32,
                        ),
                        bytes: bytes.into(),
                    }))
                } else {
                    self.cursor.as_ref().and_then(|c| c.shape.clone())
                };
                self.cursor = Some(Cursor {
                    x: info.PointerPosition.Position.x,
                    y: info.PointerPosition.Position.y,
                    visible: info.PointerPosition.Visible.as_bool(),
                    shape,
                });
            }
            let mut dirty = Vec::new();
            // Rotated rectangles require a coordinate transform. An empty list means no optimization hint.
            if self.rotation == 0 && info.TotalMetadataBufferSize > 0 {
                let mut rects = vec![
                    RECT::default();
                    (info.TotalMetadataBufferSize as usize)
                        .div_ceil(std::mem::size_of::<RECT>())
                ];
                let mut bytes = 0;
                if self
                    .duplication
                    .GetFrameDirtyRects(
                        (rects.len() * std::mem::size_of::<RECT>()) as u32,
                        rects.as_mut_ptr(),
                        &mut bytes,
                    )
                    .is_ok()
                {
                    for r in rects
                        .iter()
                        .take(bytes as usize / std::mem::size_of::<RECT>())
                    {
                        dirty.push(Rect {
                            x: r.left,
                            y: r.top,
                            width: (r.right - r.left).max(0) as u32,
                            height: (r.bottom - r.top).max(0) as u32,
                        });
                    }
                }
            }
            Ok((self.cursor.clone(), dirty))
        }
    }

    unsafe fn copy_frame(
        &mut self,
        info: DXGI_OUTDUPL_FRAME_INFO,
        resource: Option<IDXGIResource>,
    ) -> Result<Surface> {
        unsafe {
            // DXGI may deliver pointer-only updates. Reuse the last immutable
            // desktop image without synchronizing or reading back the GPU again.
            let cached = self
                .last_pixels
                .as_ref()
                .filter(|_| {
                    can_reuse_pixels(
                        info.LastPresentTime,
                        self.last_protected,
                        info.ProtectedContentMaskedOut.as_bool(),
                    )
                })
                .cloned();
            if cached.is_none() {
                self.last_protected = info.ProtectedContentMaskedOut.as_bool();
            }
            let (size, pixels) = if let Some((size, pixels)) = cached {
                (size, pixels)
            } else {
                let texture: ID3D11Texture2D = resource
                    .ok_or_else(|| MediaError::Capture("DXGI returned no desktop resource".into()))?
                    .cast()
                    .map_err(|e| capture_error("query desktop texture", e))?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    return Err(MediaError::Capture(format!(
                        "unexpected DXGI texture format {:?}",
                        desc.Format
                    )));
                }
                let size = Size::new(desc.Width, desc.Height)?;
                let recreate = self.staging.as_ref().is_none_or(|(old, _)| {
                    old.Width != desc.Width
                        || old.Height != desc.Height
                        || old.Format != desc.Format
                });
                if recreate {
                    let staging_desc = D3D11_TEXTURE2D_DESC {
                        Width: desc.Width,
                        Height: desc.Height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: desc.Format,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut staging = None;
                    self._device
                        .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                        .map_err(|e| capture_error("create CPU readback texture", e))?;
                    self.staging = Some((
                        staging_desc,
                        staging.ok_or_else(|| MediaError::Capture("no staging texture".into()))?,
                    ));
                }
                let staging = &self.staging.as_ref().expect("staging texture created").1;
                let byte_count = size.bgra_len()?;
                self.context.CopyResource(staging, &texture);
                // Reserve while the GPU copies. Every byte comes from DXGI.
                let mut pixels = Vec::with_capacity(byte_count);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|e| capture_error("map desktop texture", e))?;
                let row = size.width as usize * 4;
                if mapped.pData.is_null() || (mapped.RowPitch as usize) < row {
                    self.context.Unmap(staging, 0);
                    return Err(MediaError::Capture("invalid mapped texture layout".into()));
                }
                let base = mapped.pData.cast::<u8>();
                if mapped.RowPitch as usize == row {
                    pixels.extend_from_slice(std::slice::from_raw_parts(base, byte_count));
                } else {
                    for y in 0..size.height as usize {
                        pixels.extend_from_slice(std::slice::from_raw_parts(
                            base.add(y * mapped.RowPitch as usize),
                            row,
                        ));
                    }
                }
                self.context.Unmap(staging, 0);
                let (pixels, size) = rotate_bgra(pixels, size, self.rotation);
                let pixels = Bytes::from(pixels);
                self.last_pixels = Some((size, pixels.clone()));
                (size, pixels)
            };
            let (cursor, dirty) = self.metadata(info)?;
            Ok(Surface {
                size,
                pixels,
                cursor,
                dirty,
                latency: Duration::ZERO,
                present_time: info.LastPresentTime,
                accumulated: info.AccumulatedFrames,
                protected: self.last_protected,
            })
        }
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        // Stopping while a frame is deferred must release it as well.
        if self.frame_held {
            let _ = self.release_frame();
        }
    }
}

pub(super) struct Session {
    id: DisplayId,
    inner: Option<Duplication>,
    started: Instant,
    sequence: u64,
    stopped: bool,
    qpc_epoch: i64,
    qpc_frequency: i64,
    last_timestamp: Option<MediaTime>,
    limiter: Option<CaptureRateLimiter>,
    stats: CaptureStatistics,
}

fn qpc_micros(ticks: i64, frequency: i64) -> u64 {
    ((ticks.max(0) as u128 * 1_000_000) / frequency.max(1) as u128).min(u128::from(u64::MAX)) as u64
}

fn accept_update(
    info: DXGI_OUTDUPL_FRAME_INFO,
    limiter: &mut Option<CaptureRateLimiter>,
    frequency: i64,
) -> Result<bool> {
    let Some(limiter) = limiter else {
        return Ok(true);
    };
    let ticks = if info.LastPresentTime > 0 {
        info.LastPresentTime
    } else {
        let mut now = 0;
        unsafe { QueryPerformanceCounter(&mut now) }
            .map_err(|e| capture_error("query capture clock", e))?;
        now
    };
    Ok(limiter.accept(qpc_micros(ticks, frequency)))
}

impl Session {
    pub(super) fn open(id: &DisplayId) -> Result<Self> {
        let mut qpc_epoch = 0;
        let mut qpc_frequency = 0;
        unsafe {
            QueryPerformanceFrequency(&mut qpc_frequency)
                .map_err(|e| capture_error("query performance frequency", e))?;
            QueryPerformanceCounter(&mut qpc_epoch)
                .map_err(|e| capture_error("query performance counter", e))?;
        }
        Ok(Self {
            id: id.clone(),
            inner: Some(Duplication::open(id)?),
            started: Instant::now(),
            sequence: 0,
            stopped: false,
            qpc_epoch,
            qpc_frequency,
            last_timestamp: None,
            limiter: None,
            stats: CaptureStatistics::default(),
        })
    }
}

impl CaptureSession for Session {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>> {
        if self.stopped {
            return Err(MediaError::Closed);
        }
        if self.inner.is_none() {
            self.inner = Some(Duplication::open(&self.id)?);
        }
        let result = self.inner.as_mut().expect("duplication initialized").read(
            timeout,
            &mut self.limiter,
            &mut self.stats,
            self.qpc_frequency,
        );
        match result {
            Ok(Some(surface)) => {
                let timestamp = if surface.present_time > self.qpc_epoch {
                    qpc_micros(surface.present_time - self.qpc_epoch, self.qpc_frequency)
                } else {
                    MediaTime::from_duration(self.started.elapsed()).0
                };
                let timestamp = MediaTime(
                    self.last_timestamp
                        .map_or(timestamp, |last| timestamp.max(last.0.saturating_add(1))),
                );
                self.last_timestamp = Some(timestamp);
                let mut now = 0;
                let source_age = if surface.present_time > 0
                    && unsafe { QueryPerformanceCounter(&mut now) }.is_ok()
                {
                    Some(Duration::from_micros(qpc_micros(
                        now.saturating_sub(surface.present_time),
                        self.qpc_frequency,
                    )))
                } else {
                    None
                };
                let mut frame =
                    RawFrame::new(surface.size, self.sequence, timestamp, surface.pixels)?;
                self.sequence += 1;
                frame.cursor = surface.cursor;
                frame.dirty_rects = surface.dirty;
                frame.capture_latency = Some(surface.latency);
                frame.source_age = source_age;
                frame.source_frames_skipped = surface.accumulated.saturating_sub(1);
                frame.protected_content_masked = surface.protected;
                Ok(Some(frame))
            }
            Ok(None) => Ok(None),
            Err(error) => {
                // Recreate on the next call after access loss, mode change or device removal.
                self.inner = None;
                Err(error)
            }
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.inner = None;
    }

    fn set_frame_rate_limit(&mut self, fps: u32) -> Result<bool> {
        self.limiter = Some(CaptureRateLimiter::new(fps)?);
        Ok(true)
    }

    fn capture_statistics(&self) -> Option<CaptureStatistics> {
        Some(self.stats)
    }
}

/// A leased desktop texture on the display adapter. The capture pool never
/// overwrites a texture while any lease is alive. Submit GPU work before
/// dropping the lease, and retain the lease while using the texture.
pub struct GpuFrame {
    texture: Arc<ID3D11Texture2D>,
    pub size: Size,
    pub sequence: u64,
    pub timestamp: MediaTime,
    pub cursor: Option<Cursor>,
    pub dirty_rects: Vec<Rect>,
    pub capture_latency: Duration,
    pub source_age: Option<Duration>,
    pub source_frames_skipped: u32,
    pub protected_content_masked: bool,
}

impl GpuFrame {
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    pub fn device(&self) -> Result<ID3D11Device> {
        unsafe { self.texture.GetDevice() }.map_err(|e| capture_error("get capture device", e))
    }
}

/// DXGI capture with at most three reusable GPU textures and no CPU readback.
/// Rotated monitors use the CPU capture path until GPU rotation is supported.
pub struct GpuCaptureSession {
    id: DisplayId,
    inner: Option<Duplication>,
    pool: Vec<Arc<ID3D11Texture2D>>,
    pool_desc: Option<D3D11_TEXTURE2D_DESC>,
    epoch: i64,
    frequency: i64,
    last_timestamp: Option<MediaTime>,
    sequence: u64,
    stopped: bool,
    limiter: Option<CaptureRateLimiter>,
    stats: CaptureStatistics,
}

impl GpuCaptureSession {
    pub fn open(id: &DisplayId) -> Result<Self> {
        let inner = Duplication::open(id)?;
        if inner.rotation != 0 {
            return Err(MediaError::Unsupported(
                "GPU capture of rotated displays".into(),
            ));
        }
        let mut epoch = 0;
        let mut frequency = 0;
        unsafe {
            QueryPerformanceFrequency(&mut frequency)
                .map_err(|e| capture_error("query performance frequency", e))?;
            QueryPerformanceCounter(&mut epoch)
                .map_err(|e| capture_error("query performance counter", e))?;
        }
        Ok(Self {
            id: id.clone(),
            inner: Some(inner),
            pool: Vec::new(),
            pool_desc: None,
            epoch,
            frequency,
            last_timestamp: None,
            sequence: 0,
            stopped: false,
            limiter: None,
            stats: CaptureStatistics::default(),
        })
    }

    /// Pace before copying the acquired desktop texture.
    pub fn set_frame_rate_limit(&mut self, fps: u32) -> Result<()> {
        self.limiter = Some(CaptureRateLimiter::new(fps)?);
        Ok(())
    }

    pub fn statistics(&self) -> CaptureStatistics {
        self.stats
    }

    pub fn next_frame(&mut self, timeout: Duration) -> Result<Option<GpuFrame>> {
        if self.stopped {
            return Err(MediaError::Closed);
        }
        if self.inner.is_none() {
            let inner = Duplication::open(&self.id)?;
            if inner.rotation != 0 {
                return Err(MediaError::Unsupported(
                    "GPU capture of rotated displays".into(),
                ));
            }
            self.inner = Some(inner);
        }
        let result = self.acquire(timeout);
        if result.is_err() {
            self.inner = None;
            self.pool.clear();
            self.pool_desc = None;
        }
        result
    }

    fn acquire(&mut self, timeout: Duration) -> Result<Option<GpuFrame>> {
        let inner = self.inner.as_mut().expect("initialized duplication");
        // Do not advance the pacing clock or discard a deferred acquisition
        // while all three output textures are leased to consumers.
        if inner.deferred.is_pending()
            && self.pool.len() >= 3
            && self
                .pool
                .iter()
                .all(|texture| Arc::strong_count(texture) > 1)
        {
            std::thread::sleep(timeout.min(Duration::from_millis(10)));
            return Ok(None);
        }
        let Some(frame) =
            inner.acquire_frame(timeout, &mut self.limiter, &mut self.stats, self.frequency)?
        else {
            return Ok(None);
        };
        let info = frame.info;
        unsafe {
            let started = Instant::now();
            let copied = (|| {
                let source: ID3D11Texture2D = frame
                    .resource
                    .as_ref()
                    .ok_or_else(|| MediaError::Capture("DXGI returned no desktop resource".into()))?
                    .cast()
                    .map_err(|e| capture_error("query desktop texture", e))?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                source.GetDesc(&mut desc);
                if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    return Err(MediaError::Capture(format!(
                        "unexpected DXGI texture format {:?}",
                        desc.Format
                    )));
                }
                let size = Size::new(desc.Width, desc.Height)?;
                let target_desc = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                if self.pool_desc.as_ref().is_none_or(|old| {
                    old.Width != desc.Width
                        || old.Height != desc.Height
                        || old.Format != desc.Format
                }) {
                    self.pool.clear();
                    self.pool_desc = Some(target_desc);
                }
                let slot = self.pool.iter().position(|t| Arc::strong_count(t) == 1);
                let texture = if let Some(slot) = slot {
                    self.pool[slot].clone()
                } else if self.pool.len() < 3 {
                    let mut texture = None;
                    inner
                        ._device
                        .CreateTexture2D(&target_desc, None, Some(&mut texture))
                        .map_err(|e| capture_error("allocate capture texture", e))?;
                    let texture = Arc::new(
                        texture.ok_or_else(|| MediaError::Capture("no capture texture".into()))?,
                    );
                    self.pool.push(texture.clone());
                    texture
                } else {
                    self.stats.pool_dropped += 1;
                    return Ok(None);
                };
                inner.context.CopyResource(texture.as_ref(), &source);
                let (cursor, dirty_rects) = inner.metadata(info)?;
                let mut now = 0;
                let have_now = QueryPerformanceCounter(&mut now).is_ok();
                let source_age = (have_now && info.LastPresentTime > 0).then(|| {
                    Duration::from_micros(qpc_micros(
                        now.saturating_sub(info.LastPresentTime),
                        self.frequency,
                    ))
                });
                let time = if info.LastPresentTime > self.epoch {
                    qpc_micros(info.LastPresentTime - self.epoch, self.frequency)
                } else {
                    if !have_now {
                        return Err(MediaError::Capture(
                            "query performance counter failed".into(),
                        ));
                    }
                    qpc_micros(now.saturating_sub(self.epoch), self.frequency)
                };
                let timestamp = MediaTime(
                    self.last_timestamp
                        .map_or(time, |t| time.max(t.0.saturating_add(1))),
                );
                self.last_timestamp = Some(timestamp);
                let skipped = info.AccumulatedFrames.saturating_sub(1);
                let sequence = self.sequence;
                self.sequence += 1;
                Ok(Some(GpuFrame {
                    texture,
                    size,
                    sequence,
                    timestamp,
                    cursor,
                    dirty_rects,
                    capture_latency: started.elapsed(),
                    source_age,
                    source_frames_skipped: skipped,
                    protected_content_masked: info.ProtectedContentMaskedOut.as_bool(),
                }))
            })();
            if matches!(copied, Ok(None)) {
                // A full texture pool is temporary. Keep the final native
                // frame until a lease is available instead of losing it.
                inner.deferred.hold(frame);
                return Ok(None);
            }
            let release = inner.release_frame();
            match (copied, release) {
                (Err(e), _) | (_, Err(e)) => Err(e),
                (Ok(frame), Ok(())) => Ok(frame),
            }
        }
    }

    pub fn stop(&mut self) {
        self.stopped = true;
        self.inner = None;
        self.pool.clear();
        self.pool_desc = None;
    }
}
