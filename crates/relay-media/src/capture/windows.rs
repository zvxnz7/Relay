use super::{CaptureSession, Display, DisplayId, rotate_bgra};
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
            })
        }
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Surface>> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            let ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
            match self
                .duplication
                .AcquireNextFrame(ms, &mut info, &mut resource)
            {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                Err(e) => return Err(capture_error("acquire desktop frame", e)),
            }
            // ReleaseFrame must run even when texture copy or metadata extraction fails.
            let acquired = Instant::now();
            let result = self.copy_frame(info, resource).map(|mut frame| {
                frame.latency = acquired.elapsed();
                frame
            });
            let release = self
                .duplication
                .ReleaseFrame()
                .map_err(|e| capture_error("release desktop frame", e));
            match (result, release) {
                (Err(e), _) | (_, Err(e)) => Err(e),
                (Ok(frame), Ok(())) => Ok(Some(frame)),
            }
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
                .filter(|_| info.LastPresentTime == 0)
                .cloned();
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
                self.context.CopyResource(staging, &texture);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.context
                    .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|e| capture_error("map desktop texture", e))?;
                let row = size.width as usize * 4;
                let mut pixels = vec![0; size.bgra_len()?];
                if mapped.pData.is_null() || (mapped.RowPitch as usize) < row {
                    self.context.Unmap(staging, 0);
                    return Err(MediaError::Capture("invalid mapped texture layout".into()));
                }
                for y in 0..size.height as usize {
                    let src = std::slice::from_raw_parts(
                        (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
                        row,
                    );
                    pixels[y * row..(y + 1) * row].copy_from_slice(src);
                }
                self.context.Unmap(staging, 0);
                let (pixels, size) = rotate_bgra(pixels, size, self.rotation);
                let pixels = Bytes::from(pixels);
                self.last_pixels = Some((size, pixels.clone()));
                (size, pixels)
            };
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
            Ok(Surface {
                size,
                pixels,
                cursor: self.cursor.clone(),
                dirty,
                latency: Duration::ZERO,
                present_time: info.LastPresentTime,
                accumulated: info.AccumulatedFrames,
                protected: info.ProtectedContentMaskedOut.as_bool(),
            })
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
}

fn qpc_micros(ticks: i64, frequency: i64) -> u64 {
    ((ticks.max(0) as u128 * 1_000_000) / frequency.max(1) as u128).min(u128::from(u64::MAX)) as u64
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
        let result = self
            .inner
            .as_mut()
            .expect("duplication initialized")
            .read(timeout);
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
}
