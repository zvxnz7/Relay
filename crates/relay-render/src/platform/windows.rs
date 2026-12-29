use super::{CursorView, RenderConfig, WindowMode};
use crate::{Presentation, RenderError, Result, Viewport, geometry::checked_client, overlay};
#[cfg(feature = "native-ffmpeg")]
use relay_media::D3d11Frame;
use relay_media::{
    RawFrame, Rect, Size,
    gpu::{VideoBlitter, VideoLayer},
};
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT,
            WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN},
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::ClientToScreen,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::WaitForSingleObject},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Interface, PCWSTR},
};

mod window_input;
pub use window_input::WindowInput;
fn native(operation: &str, e: impl std::fmt::Display) -> RenderError {
    RenderError::Native(format!("{operation}: {e}"))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_DPICHANGED => {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                if style & WS_POPUP.0 == 0 && l.0 != 0 {
                    let r = *(l.0 as *const RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

struct DpiScope(DPI_AWARENESS_CONTEXT);
impl DpiScope {
    fn new() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for DpiScope {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                SetThreadDpiAwarenessContext(self.0);
            }
        }
    }
}

fn register_class() -> Result<HINSTANCE> {
    static CLASS: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| native("get module", e))?;
        let instance = HINSTANCE(module.0);
        let result = CLASS.get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: windows::core::w!("RelayNativeVideoView"),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                Err(windows::core::Error::from_thread().to_string())
            } else {
                Ok(())
            }
        });
        result
            .as_ref()
            .map_err(|e| native("register window class", e))?;
        Ok(instance)
    }
}

fn create_window(config: &RenderConfig) -> Result<HWND> {
    let _dpi = DpiScope::new();
    let instance = register_class()?;
    let bounds = config.destination.bounds;
    let (style, x, y, width, height) = match config.mode {
        WindowMode::Borderless => (
            WS_POPUP | WS_VISIBLE,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
        ),
        WindowMode::Windowed => {
            let size = config.window_size.unwrap_or(Size {
                width: bounds.width.min(1280),
                height: bounds.height.min(720),
            });
            size.bgra_len()?;
            let mut r = RECT {
                left: 0,
                top: 0,
                right: size.width as i32,
                bottom: size.height as i32,
            };
            unsafe { AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0)) }
                .map_err(|e| native("adjust window rectangle", e))?;
            let w = (r.right - r.left) as u32;
            let h = (r.bottom - r.top) as u32;
            (
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                bounds
                    .x
                    .saturating_add((bounds.width as i64 - i64::from(w)).max(0) as i32 / 2),
                bounds
                    .y
                    .saturating_add((bounds.height as i64 - i64::from(h)).max(0) as i32 / 2),
                w,
                h,
            )
        }
    };
    let title = wide(&config.title);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            windows::core::w!("RelayNativeVideoView"),
            PCWSTR(title.as_ptr()),
            style,
            x,
            y,
            width as i32,
            height as i32,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|e| native("create video window", e))
    }
}

fn display_device(display: &relay_media::Display) -> Result<ID3D11Device> {
    unsafe {
        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| native("create DXGI factory", e))?;
        let mut selected = None;
        for i in 0.. {
            let adapter = match factory.EnumAdapters1(i) {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(native("enumerate adapters", e)),
            };
            let desc = adapter.GetDesc1().map_err(|e| native("read adapter", e))?;
            let prefix = format!(
                "dxgi:{:08x}:{:08x}:",
                desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
            );
            if display.id.0.starts_with(&prefix) {
                selected = Some(adapter);
                break;
            }
        }
        let mut device = None;
        if let Some(adapter) = selected {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        } else {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }
        .map_err(|e| native("create presentation device", e))?;
        device.ok_or_else(|| native("create presentation device", "empty device"))
    }
}

fn texture(device: &ID3D11Device, size: Size) -> Result<ID3D11Texture2D> {
    size.bgra_len()?;
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.width,
        Height: size.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut result = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut result)) }
        .map_err(|e| native("create upload texture", e))?;
    result.ok_or_else(|| native("create upload texture", "empty texture"))
}

struct Presenter {
    device: ID3D11Device,
    immediate: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    wait: Option<HANDLE>,
    size: Size,
    back: Option<ID3D11Texture2D>,
    target: Option<ID3D11RenderTargetView>,
    blitter: Option<(Size, DXGI_FORMAT, VideoBlitter)>,
    upload: Option<(Size, ID3D11Texture2D)>,
    cursor: Option<(Arc<relay_media::CursorShape>, ID3D11Texture2D)>,
    overlay: Option<(String, Size, ID3D11Texture2D)>,
}

impl Presenter {
    fn new(hwnd: HWND, device: ID3D11Device, size: Size) -> Result<Self> {
        unsafe {
            let dxgi: IDXGIDevice = device.cast().map_err(|e| native("query DXGI device", e))?;
            let adapter = dxgi
                .GetAdapter()
                .map_err(|e| native("get presentation adapter", e))?;
            let factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| native("get presentation factory", e))?;
            let flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.width,
                Height: size.height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: flags,
                ..Default::default()
            };
            let swap = factory
                .CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)
                .map_err(|e| native("create flip-model swap chain", e))?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            let wait = if let Ok(swap2) = swap.cast::<IDXGISwapChain2>() {
                swap2
                    .SetMaximumFrameLatency(1)
                    .map_err(|e| native("limit swap-chain latency", e))?;
                let handle = swap2.GetFrameLatencyWaitableObject();
                if handle.is_invalid() {
                    None
                } else {
                    Some(handle)
                }
            } else {
                None
            };
            let immediate = device
                .GetImmediateContext()
                .map_err(|e| native("get D3D11 context", e))?;
            let mut p = Self {
                device,
                immediate,
                swap,
                wait,
                size,
                back: None,
                target: None,
                blitter: None,
                upload: None,
                cursor: None,
                overlay: None,
            };
            p.load_back()?;
            Ok(p)
        }
    }

    fn load_back(&mut self) -> Result<()> {
        unsafe {
            let back: ID3D11Texture2D = self
                .swap
                .GetBuffer(0)
                .map_err(|e| native("get swap-chain buffer", e))?;
            let mut target = None;
            self.device
                .CreateRenderTargetView(&back, None, Some(&mut target))
                .map_err(|e| native("create swap-chain render target", e))?;
            self.target = Some(target.ok_or_else(|| native("create render target", "empty view"))?);
            self.back = Some(back);
            Ok(())
        }
    }

    fn resize(&mut self, size: Size) -> Result<()> {
        if self.size == size {
            return Ok(());
        }
        self.blitter = None;
        self.target = None;
        self.back = None;
        unsafe {
            self.immediate.ClearState();
            self.swap
                .ResizeBuffers(
                    2,
                    size.width,
                    size.height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
                )
                .map_err(|e| native("resize swap chain", e))?;
        }
        self.size = size;
        self.load_back()
    }

    fn upload(&mut self, frame: &RawFrame) -> Result<ID3D11Texture2D> {
        if frame.pixels.len() != frame.size.bgra_len()? {
            return Err(RenderError::Invalid("invalid BGRA frame length".into()));
        }
        if self
            .upload
            .as_ref()
            .is_none_or(|(size, _)| *size != frame.size)
        {
            self.upload = Some((frame.size, texture(&self.device, frame.size)?));
        }
        let tex = &self.upload.as_ref().unwrap().1;
        unsafe {
            self.immediate.UpdateSubresource(
                tex,
                0,
                None,
                frame.pixels.as_ptr().cast(),
                frame.size.width * 4,
                0,
            );
        }
        Ok(tex.clone())
    }

    fn prepare_layers(
        &mut self,
        cursor: Option<CursorView<'_>>,
        overlay_text: Option<&str>,
        viewport: Viewport,
    ) -> Result<Vec<(ID3D11Texture2D, Rect, Rect)>> {
        let mut layers = Vec::new();
        if let Some(view) = cursor
            && let Some((src, dst)) = overlay::cursor_rects(view, viewport)
            && let Some(shape) = view.cursor.shape.as_ref()
        {
            if self
                .cursor
                .as_ref()
                .is_none_or(|(old, _)| !Arc::ptr_eq(old, shape))
            {
                let Some(pixels) = overlay::cursor_pixels(shape) else {
                    return Ok(layers);
                };
                let tex = texture(&self.device, shape.size)?;
                unsafe {
                    self.immediate.UpdateSubresource(
                        &tex,
                        0,
                        None,
                        pixels.as_ptr().cast(),
                        shape.size.width * 4,
                        0,
                    );
                }
                self.cursor = Some((shape.clone(), tex));
            }
            layers.push((self.cursor.as_ref().unwrap().1.clone(), src, dst));
        }
        if let Some(text) = overlay_text {
            if self.overlay.as_ref().is_none_or(|(old, _, _)| old != text) {
                let (size, pixels) = overlay::text_pixels(text);
                let tex = texture(&self.device, size)?;
                unsafe {
                    self.immediate.UpdateSubresource(
                        &tex,
                        0,
                        None,
                        pixels.as_ptr().cast(),
                        size.width * 4,
                        0,
                    );
                }
                self.overlay = Some((text.into(), size, tex));
            }
            let (_, size, tex) = self.overlay.as_ref().unwrap();
            let width = size.width.min(self.size.width.saturating_sub(8));
            let height = size.height.min(self.size.height.saturating_sub(8));
            if width > 0 && height > 0 {
                layers.push((
                    tex.clone(),
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    Rect {
                        x: 8,
                        y: 8,
                        width,
                        height,
                    },
                ));
            }
        } else {
            self.overlay = None;
        }
        Ok(layers)
    }

    fn wait_for_slot(&self, blocking: bool) -> Result<bool> {
        unsafe {
            if let Some(wait) = self.wait {
                let status = WaitForSingleObject(wait, if blocking { 1000 } else { 0 });
                if status == WAIT_TIMEOUT && !blocking {
                    return Ok(false);
                }
                if status != WAIT_OBJECT_0 {
                    return Err(native("wait for frame latency", format!("{status:?}")));
                }
            }
        }
        Ok(true)
    }

    // A native-sized BGRA frame with no layers already matches the flip
    // chain. Upload it once, skipping the intermediate texture and video pass.
    fn present_bgra(&self, frame: &RawFrame, vsync: bool) -> Result<()> {
        if frame.size != self.size || frame.pixels.len() != self.size.bgra_len()? {
            return Err(RenderError::Invalid("invalid direct BGRA upload".into()));
        }
        let back = self
            .back
            .as_ref()
            .ok_or_else(|| RenderError::Invalid("missing back buffer".into()))?;
        unsafe {
            self.immediate.UpdateSubresource(
                back,
                0,
                None,
                frame.pixels.as_ptr().cast(),
                frame.size.width * 4,
                0,
            );
            self.swap
                .Present(u32::from(vsync), DXGI_PRESENT(0))
                .ok()
                .map_err(|e| native("present BGRA frame", e))
        }
    }

    fn present(
        &mut self,
        input: (&ID3D11Texture2D, u32),
        viewport: Viewport,
        cursor: Option<CursorView<'_>>,
        overlay: Option<&str>,
        vsync: bool,
    ) -> Result<()> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            input.0.GetDesc(&mut desc);
            let texture_size = Size::new(desc.Width, desc.Height)?;
            if self
                .blitter
                .as_ref()
                .is_none_or(|(s, f, _)| *s != texture_size || *f != desc.Format)
            {
                self.blitter = Some((
                    texture_size,
                    desc.Format,
                    VideoBlitter::new(
                        &self.device,
                        texture_size,
                        self.size,
                        desc.Format,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        60,
                    )?,
                ));
            }
            let owned_layers = self.prepare_layers(cursor, overlay, viewport)?;
            let layers: Vec<_> = owned_layers
                .iter()
                .map(|(tex, src, dst)| VideoLayer {
                    texture: tex,
                    slice: 0,
                    source: *src,
                    destination: *dst,
                })
                .collect();
            self.blitter.as_mut().unwrap().2.blit_layers(
                input,
                (self.back.as_ref().unwrap(), 0),
                viewport.source,
                viewport.destination,
                &layers,
            )?;
            self.swap
                .Present(u32::from(vsync), DXGI_PRESENT(0))
                .ok()
                .map_err(|e| native("present frame", e))
        }
    }

    fn pattern(&mut self, tick: u64, vsync: bool) -> Result<()> {
        unsafe {
            let target = self
                .target
                .as_ref()
                .ok_or_else(|| native("draw test pattern", "no target"))?;
            self.immediate
                .ClearRenderTargetView(target, &[0.025, 0.045, 0.075, 1.0]);
            let context: ID3D11DeviceContext1 = self
                .immediate
                .cast()
                .map_err(|e| native("query D3D11.1 context", e))?;
            let w = self.size.width as i32;
            let h = self.size.height as i32;
            let colors = [
                [0.10, 0.48, 0.82, 1.0],
                [0.12, 0.72, 0.47, 1.0],
                [0.90, 0.38, 0.18, 1.0],
            ];
            for (i, color) in colors.iter().enumerate() {
                let band = (h / 7).max(1);
                let y = ((tick as i64 * (2 + i as i64) + i as i64 * i64::from(h) / 3)
                    % i64::from(h)) as i32;
                let r = RECT {
                    left: 0,
                    top: y,
                    right: w,
                    bottom: (y + band).min(h),
                };
                context.ClearView(target, color, Some(&[r]));
            }
            let bw = (w / 8).max(1);
            let x = (tick as i64 * 13 % i64::from((w - bw + 1).max(1))) as i32;
            context.ClearView(
                target,
                &[0.85, 0.82, 0.20, 1.0],
                Some(&[RECT {
                    left: x,
                    top: h / 3,
                    right: (x + bw).min(w),
                    bottom: (h / 3 + h / 5).min(h),
                }]),
            );
            self.swap
                .Present(u32::from(vsync), DXGI_PRESENT(0))
                .ok()
                .map_err(|e| native("present test pattern", e))
        }
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        if let Some(handle) = self.wait.take() {
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

/// A thread-affine D3D11 video view. One instance owns one swap chain.
pub struct NativeRenderer {
    hwnd: HWND,
    owned: bool,
    config: RenderConfig,
    presenter: Option<Presenter>,
    overlay: Option<String>,
    _thread: PhantomData<Rc<()>>,
}

impl NativeRenderer {
    pub fn open(config: RenderConfig) -> Result<Self> {
        let hwnd = create_window(&config)?;
        Ok(Self {
            hwnd,
            owned: true,
            config,
            presenter: None,
            overlay: None,
            _thread: PhantomData,
        })
    }

    /// Attach to a host-owned native window on the current thread.
    ///
    /// # Safety
    /// The HWND must remain valid until this renderer is dropped. The host
    /// owns its message loop and must call presentation on the window thread.
    pub unsafe fn attach(hwnd: HWND, config: RenderConfig) -> Result<Self> {
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err(RenderError::Invalid("invalid HWND".into()));
        }
        Ok(Self {
            hwnd,
            owned: false,
            config,
            presenter: None,
            overlay: None,
            _thread: PhantomData,
        })
    }

    pub fn poll(&mut self) -> Result<bool> {
        unsafe {
            if !IsWindow(Some(self.hwnd)).as_bool() {
                return Ok(false);
            }
            if self.owned {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            Ok(IsWindow(Some(self.hwnd)).as_bool())
        }
    }

    pub fn client_bounds(&self) -> Result<Rect> {
        let _dpi = DpiScope::new();
        unsafe {
            let mut r = RECT::default();
            GetClientRect(self.hwnd, &mut r).map_err(|e| native("get client rectangle", e))?;
            let mut origin = POINT::default();
            if !ClientToScreen(self.hwnd, &mut origin).as_bool() {
                return Err(native("map client origin", "ClientToScreen failed"));
            }
            Ok(Rect {
                x: origin.x,
                y: origin.y,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
            })
        }
    }

    pub fn set_overlay(&mut self, text: Option<&str>) {
        self.overlay = text.map(str::to_owned);
    }
    pub fn set_scaling(&mut self, mode: crate::ScaleMode) {
        self.config.scaling = mode;
    }

    fn ensure(&mut self, device: Option<ID3D11Device>) -> Result<Size> {
        let bounds = self.client_bounds()?;
        let size = checked_client(bounds.width, bounds.height)?;
        let changed = device.as_ref().is_some_and(|d| {
            self.presenter
                .as_ref()
                .is_some_and(|p| p.device.as_raw() != d.as_raw())
        });
        if changed {
            self.presenter = None;
        }
        if self.presenter.is_none() {
            let device = match device {
                Some(d) => d,
                None => display_device(&self.config.destination)?,
            };
            self.presenter = Some(Presenter::new(self.hwnd, device, size)?);
        }
        self.presenter.as_mut().unwrap().resize(size)?;
        Ok(size)
    }

    pub fn present(
        &mut self,
        frame: &RawFrame,
        cursor: Option<CursorView<'_>>,
    ) -> Result<Presentation> {
        self.submit_bgra(frame, cursor, true)?
            .ok_or_else(|| native("present frame", "timed out"))
    }

    /// A busy swap chain must not stall input dispatch or decoding. The
    /// caller retains the newest decoded frame and retries on a later wake.
    pub fn try_present(&mut self, frame: &RawFrame) -> Result<Option<Presentation>> {
        self.submit_bgra(frame, None, false)
    }

    fn submit_bgra(
        &mut self,
        frame: &RawFrame,
        cursor: Option<CursorView<'_>>,
        blocking: bool,
    ) -> Result<Option<Presentation>> {
        let started = Instant::now();
        let size = self.ensure(None)?;
        let viewport = Viewport::new(frame.size, size, self.config.scaling)?;
        let presenter = self.presenter.as_mut().unwrap();
        if !presenter.wait_for_slot(blocking)? {
            return Ok(None);
        }
        if frame.size == size && cursor.is_none() && self.overlay.is_none() {
            presenter.present_bgra(frame, self.config.vsync)?;
        } else {
            let texture = presenter.upload(frame)?;
            presenter.present(
                (&texture, 0),
                viewport,
                cursor,
                self.overlay.as_deref(),
                self.config.vsync,
            )?;
        }
        Ok(Some(Presentation {
            submit_latency: started.elapsed(),
        }))
    }

    #[cfg(feature = "native-ffmpeg")]
    pub fn present_gpu(
        &mut self,
        frame: &D3d11Frame,
        cursor: Option<CursorView<'_>>,
    ) -> Result<Presentation> {
        let started = Instant::now();
        let (texture, slice) = frame.texture();
        let device = unsafe { texture.GetDevice() }.map_err(|e| native("get decoder device", e))?;
        let size = self.ensure(Some(device))?;
        let viewport = Viewport::new(frame.size, size, self.config.scaling)?;
        let presenter = self.presenter.as_mut().unwrap();
        presenter.wait_for_slot(true)?;
        presenter.present(
            (texture, slice),
            viewport,
            cursor,
            self.overlay.as_deref(),
            self.config.vsync,
        )?;
        Ok(Presentation {
            submit_latency: started.elapsed(),
        })
    }

    /// Draw a deterministic moving GPU pattern for repeatable capture tests.
    pub fn present_test_pattern(&mut self, tick: u64) -> Result<Presentation> {
        let started = Instant::now();
        self.ensure(None)?;
        self.presenter
            .as_mut()
            .unwrap()
            .pattern(tick, self.config.vsync)?;
        Ok(Presentation {
            submit_latency: started.elapsed(),
        })
    }
}

impl Drop for NativeRenderer {
    fn drop(&mut self) {
        self.presenter = None;
        if self.owned && unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}
