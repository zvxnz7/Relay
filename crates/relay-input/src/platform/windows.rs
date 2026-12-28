use super::{CaptureEnd, CaptureMode, CaptureNotice, CaptureOptions, CaptureStats};
use crate::{
    Button, DisplayId, InjectionBackend, InputError, InputKind, KeyCode, Point, Rect, Result,
    Router, Routing, State, denormalize, enumerate_displays,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError, bounded};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

// Marks our own cursor restoration as injected. All injected input is excluded from capture.
const EXTRA_INFO: usize = 0x524c_5949;
const STOP_MESSAGE: u32 = WM_APP + 41;
const WARP_MESSAGE: u32 = WM_APP + 42;

fn native(message: impl std::fmt::Display) -> InputError {
    InputError::Native(message.to_string())
}

fn send(inputs: &[INPUT]) -> Result<()> {
    let n = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if n as usize != inputs.len() {
        return Err(native(format!(
            "SendInput inserted {n}/{} events; check desktop and integrity levels",
            inputs.len()
        )));
    }
    Ok(())
}

fn mouse(flags: u32, dx: i32, dy: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

fn key_input(key: KeyCode, state: State) -> INPUT {
    let (scan, extended, _) = key.codes();
    let (vk, scan, mut flags) = if key == KeyCode::Pause {
        (VK_PAUSE, 0, 0)
    } else {
        (
            0,
            scan,
            KEYEVENTF_SCANCODE | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 },
        )
    };
    if state == State::Up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EXTRA_INFO,
            },
        },
    }
}

fn virtual_bounds() -> Result<Rect> {
    let displays = enumerate_displays().map_err(|e| native(e.to_string()))?;
    let first = displays
        .first()
        .ok_or_else(|| native("no attached displays"))?
        .bounds;
    let (mut l, mut t, mut r, mut b) = (
        i64::from(first.x),
        i64::from(first.y),
        i64::from(first.x) + i64::from(first.width),
        i64::from(first.y) + i64::from(first.height),
    );
    for d in &displays {
        l = l.min(i64::from(d.bounds.x));
        t = t.min(i64::from(d.bounds.y));
        r = r.max(i64::from(d.bounds.x) + i64::from(d.bounds.width));
        b = b.max(i64::from(d.bounds.y) + i64::from(d.bounds.height));
    }
    Ok(Rect {
        x: l as i32,
        y: t as i32,
        width: (r - l) as u32,
        height: (b - t) as u32,
    })
}

unsafe extern "system" fn monitor_callback(
    _: HMONITOR,
    _: HDC,
    rect: *mut windows_sys::Win32::Foundation::RECT,
    data: LPARAM,
) -> i32 {
    if rect.is_null() || data == 0 {
        return 0;
    }
    let r = unsafe { *rect };
    let list = unsafe { &mut *(data as *mut Vec<(i32, i32, i32, i32)>) };
    list.push((r.left, r.top, r.right, r.bottom));
    1
}

fn monitor_signature() -> Option<Vec<(i32, i32, i32, i32)>> {
    let mut list = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(monitor_callback),
            &mut list as *mut _ as LPARAM,
        )
    };
    if ok == 0 {
        return None;
    }
    list.sort_unstable();
    Some(list)
}

fn physical_signature() -> Option<Vec<(i32, i32, i32, i32)>> {
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if previous.is_null() {
            return None;
        }
        let signature = monitor_signature();
        let _ = SetThreadDpiAwarenessContext(previous);
        signature
    }
}

fn absolute_mouse(point: Point, bounds: Rect) -> INPUT {
    fn axis(p: i32, origin: i32, len: u32) -> i32 {
        if len <= 1 {
            return 0;
        }
        let offset = (i64::from(p) - i64::from(origin)).clamp(0, i64::from(len - 1));
        ((offset * 65535 + i64::from(len - 1) / 2) / i64::from(len - 1)) as i32
    }
    mouse(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        axis(point.x, bounds.x, bounds.width),
        axis(point.y, bounds.y, bounds.height),
        0,
    )
}

/// SendInput targets the selected physical display on this machine.
pub struct WindowsInjector {
    display: Rect,
    desktop: Rect,
    signature: Vec<(i32, i32, i32, i32)>,
    last_topology_check: Instant,
}
impl WindowsInjector {
    pub fn open(id: &DisplayId) -> Result<Self> {
        let display = enumerate_displays()
            .map_err(|e| native(e.to_string()))?
            .into_iter()
            .find(|d| &d.id == id)
            .ok_or_else(|| InputError::Invalid("display is disconnected".into()))?
            .bounds;
        let signature =
            physical_signature().ok_or_else(|| native("cannot enumerate physical monitors"))?;
        Ok(Self {
            display,
            desktop: virtual_bounds()?,
            signature,
            last_topology_check: Instant::now(),
        })
    }
}
impl InjectionBackend for WindowsInjector {
    fn inject(&mut self, kind: InputKind) -> Result<()> {
        kind.validate()?;
        match kind {
            InputKind::Key { key, state } => send(&[key_input(key, state)]),
            InputKind::KeyRepeat(key) => send(&[key_input(key, State::Down)]),
            InputKind::Absolute(p) => {
                if self.last_topology_check.elapsed() >= Duration::from_millis(500) {
                    self.last_topology_check = Instant::now();
                    if physical_signature().as_ref() != Some(&self.signature) {
                        return Err(native(
                            "display topology changed; reopen the injection session",
                        ));
                    }
                }
                let p = denormalize(self.display, p)?;
                send(&[absolute_mouse(p, self.desktop)])
            }
            InputKind::Relative { dx, dy } => send(&[mouse(MOUSEEVENTF_MOVE, dx, dy, 0)]),
            InputKind::Button { button, state } => {
                let (down, up, data) = match button {
                    Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                    Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                    Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                    Button::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
                    Button::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
                };
                send(&[mouse(
                    if state == State::Down { down } else { up },
                    0,
                    0,
                    data,
                )])
            }
            InputKind::Scroll {
                vertical,
                horizontal,
            } => {
                let mut inputs = Vec::with_capacity(2);
                if vertical != 0 {
                    inputs.push(mouse(MOUSEEVENTF_WHEEL, 0, 0, vertical as u32));
                }
                if horizontal != 0 {
                    inputs.push(mouse(MOUSEEVENTF_HWHEEL, 0, 0, horizontal as u32));
                }
                if inputs.is_empty() {
                    Ok(())
                } else {
                    send(&inputs)
                }
            }
        }
    }
}

struct Shared {
    reason: AtomicU8,
    started: Instant,
    heartbeat_us: AtomicU64,
    lease: Duration,
    received: AtomicU64,
    ignored: AtomicU64,
    dropped: AtomicU64,
    coalesced: AtomicU64,
    callback_ns: AtomicU64,
}
impl Shared {
    fn micros(&self) -> u64 {
        self.started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }
    fn end(&self, reason: u8) {
        let _ = self
            .reason
            .compare_exchange(0, reason, Ordering::AcqRel, Ordering::Acquire);
    }
    fn alive(&self) -> bool {
        if self.reason.load(Ordering::Acquire) != 0 {
            return false;
        }
        if self
            .micros()
            .saturating_sub(self.heartbeat_us.load(Ordering::Acquire))
            >= self.lease.as_micros() as u64
        {
            self.end(3);
            return false;
        }
        true
    }
    fn end_reason(&self) -> CaptureEnd {
        match self.reason.load(Ordering::Acquire) {
            1 => CaptureEnd::Stopped,
            2 => CaptureEnd::Emergency,
            3 => CaptureEnd::Timeout,
            4 => CaptureEnd::Backpressure,
            6 => CaptureEnd::TopologyChanged,
            _ => CaptureEnd::NativeFailure,
        }
    }
}

struct Context {
    router: Router,
    mode: CaptureMode,
    anchor: Point,
    desktop: Rect,
    pending_warp: Option<Point>,
    sender: Sender<Routing>,
    shared: Arc<Shared>,
}

// Keep the Windows cursor anchored while routing. Suppressing a low-level mouse
// message alone does not provide an unbounded relative pointer at a screen edge.
fn warp_destination(
    mode: CaptureMode,
    event: crate::CaptureEvent,
    before: bool,
    after: bool,
    anchor: Point,
    position: Point,
) -> Option<Point> {
    if mode != CaptureMode::RouteAndSuppress {
        return None;
    }
    match event {
        crate::CaptureEvent::Move(_) if !before && after => Some(anchor),
        crate::CaptureEvent::Relative { .. } if before && after => Some(anchor),
        crate::CaptureEvent::Relative { .. } if before && !after => Some(position),
        _ => None,
    }
}
thread_local! { static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) }; }

fn publish(ctx: &mut Context, mut routing: Routing) -> bool {
    let suppress = routing.suppress_local && ctx.mode == CaptureMode::RouteAndSuppress;
    routing.suppress_local = suppress;
    routing.sequence = ctx.shared.received.load(Ordering::Relaxed);
    routing.timestamp_us = ctx.shared.micros();
    if routing.actions.is_empty() {
        return suppress;
    }
    let motion = routing.actions.iter().all(|a| {
        matches!(
            a,
            crate::RouteAction::Send {
                kind: InputKind::Absolute(_),
                ..
            }
        )
    });
    match ctx.sender.try_send(routing) {
        Ok(()) => suppress,
        Err(TrySendError::Full(_)) if motion => {
            ctx.shared.dropped.fetch_add(1, Ordering::Relaxed);
            suppress
        }
        Err(_) => {
            ctx.shared.end(4);
            unsafe {
                PostQuitMessage(0);
            }
            false
        }
    }
}

fn process(event: crate::CaptureEvent) -> bool {
    let start = Instant::now();
    let result = CONTEXT.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(ctx) = slot.as_mut() else {
            return false;
        };
        if !ctx.shared.alive() {
            unsafe {
                PostQuitMessage(0);
            }
            return false;
        }
        if ctx.mode == CaptureMode::RouteAndSuppress
            && ctx.pending_warp.is_some()
            && matches!(event, crate::CaptureEvent::Move(_))
        {
            return true;
        }
        ctx.shared.received.fetch_add(1, Ordering::Relaxed);
        let remote_before = ctx.router.active_target().is_some();
        let position_before = ctx.router.position();
        let event = match event {
            crate::CaptureEvent::Move(p)
                if ctx.mode == CaptureMode::RouteAndSuppress && remote_before =>
            {
                if ctx.pending_warp.is_some() {
                    return true;
                }
                crate::CaptureEvent::Relative {
                    dx: p.x.saturating_sub(ctx.anchor.x),
                    dy: p.y.saturating_sub(ctx.anchor.y),
                }
            }
            other => other,
        };
        let routing = ctx.router.handle(event);
        if !ctx.router.is_armed() {
            ctx.shared.end(2);
            unsafe {
                PostQuitMessage(0);
            }
            return false;
        }
        let remote_after = ctx.router.active_target().is_some();
        let mut warp = false;
        if ctx.mode == CaptureMode::RouteAndSuppress {
            if matches!(event, crate::CaptureEvent::Key { .. })
                && ctx.router.position() != position_before
            {
                ctx.pending_warp = Some(ctx.router.position());
                if unsafe { PostThreadMessageW(GetCurrentThreadId(), WARP_MESSAGE, 0, 0) } == 0 {
                    ctx.shared.end(5);
                    unsafe {
                        PostQuitMessage(0);
                    }
                    return false;
                }
            }
            if let crate::CaptureEvent::Move(p) = event
                && !remote_after
            {
                ctx.anchor = p;
            }
            if let Some(point) = warp_destination(
                ctx.mode,
                event,
                remote_before,
                remote_after,
                ctx.anchor,
                ctx.router.position(),
            ) {
                ctx.pending_warp = Some(point);
                warp = true;
                if unsafe { PostThreadMessageW(GetCurrentThreadId(), WARP_MESSAGE, 0, 0) } == 0 {
                    ctx.shared.end(5);
                    unsafe {
                        PostQuitMessage(0);
                    }
                    return false;
                }
            }
        }
        let suppress = publish(ctx, routing);
        suppress || (warp && ctx.shared.alive())
    });
    CONTEXT.with(|cell| {
        if let Ok(slot) = cell.try_borrow()
            && let Some(ctx) = slot.as_ref()
        {
            ctx.shared.callback_ns.fetch_add(
                start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64,
                Ordering::Relaxed,
            );
        }
    });
    result
}

fn ignored() {
    CONTEXT.with(|cell| {
        if let Ok(slot) = cell.try_borrow()
            && let Some(ctx) = slot.as_ref()
        {
            ctx.shared.ignored.fetch_add(1, Ordering::Relaxed);
        }
    });
}

unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handled = std::panic::catch_unwind(|| {
        if code < 0 {
            return false;
        }
        let data = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        if data.flags & LLKHF_INJECTED != 0 || data.dwExtraInfo == EXTRA_INFO {
            ignored();
            return false;
        }
        let state = match w as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => State::Down,
            WM_KEYUP | WM_SYSKEYUP => State::Up,
            _ => return false,
        };
        let key = if data.vkCode == u32::from(VK_PAUSE) {
            Some(KeyCode::Pause)
        } else {
            KeyCode::from_scan(data.scanCode as u16, data.flags & LLKHF_EXTENDED != 0)
        };
        match key {
            Some(key) => process(crate::CaptureEvent::Key { key, state }),
            None => {
                state == State::Down
                    && CONTEXT.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|s| {
                                s.as_ref().map(|ctx| {
                                    ctx.mode == CaptureMode::RouteAndSuppress
                                        && ctx.shared.alive()
                                        && ctx.router.active_target().is_some()
                                })
                            })
                            .unwrap_or(false)
                    })
            }
        }
    })
    .unwrap_or_else(|_| {
        unsafe {
            PostQuitMessage(0);
        }
        false
    });
    if handled {
        1
    } else {
        unsafe { CallNextHookEx(null_mut(), code, w, l) }
    }
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handled = std::panic::catch_unwind(|| {
        if code < 0 {
            return false;
        }
        let data = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
        if data.flags & LLMHF_INJECTED != 0 || data.dwExtraInfo == EXTRA_INFO {
            ignored();
            return false;
        }
        let button = |button, state| crate::CaptureEvent::Button { button, state };
        let event = match w as u32 {
            WM_MOUSEMOVE => crate::CaptureEvent::Move(Point {
                x: data.pt.x,
                y: data.pt.y,
            }),
            WM_LBUTTONDOWN => button(Button::Left, State::Down),
            WM_LBUTTONUP => button(Button::Left, State::Up),
            WM_RBUTTONDOWN => button(Button::Right, State::Down),
            WM_RBUTTONUP => button(Button::Right, State::Up),
            WM_MBUTTONDOWN => button(Button::Middle, State::Down),
            WM_MBUTTONUP => button(Button::Middle, State::Up),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let b = match data.mouseData >> 16 {
                    1 => Button::Back,
                    2 => Button::Forward,
                    _ => return false,
                };
                button(
                    b,
                    if w as u32 == WM_XBUTTONDOWN {
                        State::Down
                    } else {
                        State::Up
                    },
                )
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let delta = ((data.mouseData >> 16) as u16 as i16) as i32;
                if w as u32 == WM_MOUSEWHEEL {
                    crate::CaptureEvent::Scroll {
                        vertical: delta,
                        horizontal: 0,
                    }
                } else {
                    crate::CaptureEvent::Scroll {
                        vertical: 0,
                        horizontal: delta,
                    }
                }
            }
            _ => return false,
        };
        process(event)
    })
    .unwrap_or_else(|_| {
        unsafe {
            PostQuitMessage(0);
        }
        false
    });
    if handled {
        1
    } else {
        unsafe { CallNextHookEx(null_mut(), code, w, l) }
    }
}

fn modifier_held(k: KeyCode) -> bool {
    let vk = match k {
        KeyCode::ControlLeft => VK_LCONTROL,
        KeyCode::ControlRight => VK_RCONTROL,
        KeyCode::ShiftLeft => VK_LSHIFT,
        KeyCode::ShiftRight => VK_RSHIFT,
        KeyCode::AltLeft => VK_LMENU,
        KeyCode::AltRight => VK_RMENU,
        KeyCode::MetaLeft => VK_LWIN,
        KeyCode::MetaRight => VK_RWIN,
        _ => return false,
    };
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

fn run_hooks(
    mut router: Router,
    options: CaptureOptions,
    sender: Sender<Routing>,
    shared: Arc<Shared>,
    ready: std::sync::mpsc::Sender<Result<u32>>,
) {
    unsafe {
        let dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if dpi.is_null() {
            let _ = ready.send(Err(native("cannot set thread DPI awareness")));
            shared.end(5);
            return;
        }
        let mut point: POINT = zeroed();
        let mut msg: MSG = zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        if GetCursorPos(&mut point) == 0 {
            let _ = SetThreadDpiAwarenessContext(dpi);
            let _ = ready.send(Err(native("cannot read cursor position")));
            shared.end(5);
            return;
        }
        let anchor = Point {
            x: point.x,
            y: point.y,
        };
        let signature = monitor_signature();
        let mut expected: Vec<_> = router
            .display_bounds()
            .map(|r| {
                (
                    r.x,
                    r.y,
                    r.x.saturating_add(r.width as i32),
                    r.y.saturating_add(r.height as i32),
                )
            })
            .collect();
        expected.sort_unstable();
        if signature.as_ref() != Some(&expected) {
            let _ = SetThreadDpiAwarenessContext(dpi);
            shared.end(6);
            let _ = ready.send(Err(native("display topology changed; enumerate again")));
            return;
        }
        let desktop = match virtual_bounds() {
            Ok(bounds) => bounds,
            Err(error) => {
                let _ = SetThreadDpiAwarenessContext(dpi);
                shared.end(5);
                let _ = ready.send(Err(error));
                return;
            }
        };
        let mut last_topology_check = Instant::now();
        router.rebase(anchor);
        router.seed_modifiers(modifier_held);
        CONTEXT.with(|c| {
            *c.borrow_mut() = Some(Context {
                router,
                mode: options.mode,
                anchor,
                desktop,
                pending_warp: None,
                sender,
                shared: shared.clone(),
            })
        });
        let module = GetModuleHandleW(null());
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), module, 0);
        let mouse_hook_handle = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0);
        let timer = SetTimer(null_mut(), 0, 50, None);
        if keyboard.is_null() || mouse_hook_handle.is_null() || timer == 0 {
            if !keyboard.is_null() {
                UnhookWindowsHookEx(keyboard);
            }
            if !mouse_hook_handle.is_null() {
                UnhookWindowsHookEx(mouse_hook_handle);
            }
            if timer != 0 {
                KillTimer(null_mut(), timer);
            }
            CONTEXT.with(|c| *c.borrow_mut() = None);
            let _ = SetThreadDpiAwarenessContext(dpi);
            shared.end(5);
            let _ = ready.send(Err(native(
                "cannot install low-level hooks or watchdog timer",
            )));
            return;
        }
        if ready.send(Ok(GetCurrentThreadId())).is_ok() {
            while shared.alive() {
                let status = GetMessageW(&mut msg, null_mut(), 0, 0);
                if status <= 0 {
                    if status < 0 {
                        shared.end(5);
                    }
                    break;
                }
                match msg.message {
                    STOP_MESSAGE => break,
                    WM_TIMER => {
                        if !shared.alive() {
                            break;
                        }
                        if last_topology_check.elapsed() >= Duration::from_millis(500) {
                            last_topology_check = Instant::now();
                            if monitor_signature() != signature {
                                shared.end(6);
                                break;
                            }
                        }
                    }
                    WARP_MESSAGE => {
                        let warp = CONTEXT.with(|c| {
                            let mut slot = c.borrow_mut();
                            slot.as_mut().and_then(|ctx| {
                                ctx.pending_warp.take().map(|point| {
                                    ctx.anchor = point;
                                    (point, ctx.desktop)
                                })
                            })
                        });
                        if let Some((point, desktop)) = warp
                            && send(&[absolute_mouse(point, desktop)]).is_err()
                        {
                            shared.end(5);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        shared.end(1);
        UnhookWindowsHookEx(keyboard);
        UnhookWindowsHookEx(mouse_hook_handle);
        KillTimer(null_mut(), timer);
        CONTEXT.with(|c| *c.borrow_mut() = None);
        let _ = SetThreadDpiAwarenessContext(dpi);
    }
}

/// Explicitly started, leased hook session. Suppression is disabled by default.
pub struct NativeCapture {
    receiver: Receiver<Routing>,
    shared: Arc<Shared>,
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
    pending: Option<Routing>,
    delivered: Option<Arc<crate::RemoteTarget>>,
    ended: bool,
}
impl NativeCapture {
    pub fn start(router: Router, options: CaptureOptions) -> Result<Self> {
        options.validate()?;
        let (sender, receiver) = bounded(options.queue_capacity);
        let shared = Arc::new(Shared {
            reason: AtomicU8::new(0),
            started: Instant::now(),
            heartbeat_us: AtomicU64::new(0),
            lease: options.lease_timeout,
            received: AtomicU64::new(0),
            ignored: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            coalesced: AtomicU64::new(0),
            callback_ns: AtomicU64::new(0),
        });
        let s = shared.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = thread::Builder::new()
            .name("relay-input-hooks".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_hooks(router, options, sender, s.clone(), tx)
                }));
                if result.is_err() {
                    s.end(5);
                }
            })
            .map_err(native)?;
        let thread_id = match rx.recv().map_err(native)? {
            Ok(id) => id,
            Err(e) => {
                let _ = worker.join();
                return Err(e);
            }
        };
        Ok(Self {
            receiver,
            shared,
            thread_id,
            worker: Some(worker),
            pending: None,
            delivered: None,
            ended: false,
        })
    }
    pub fn heartbeat(&self) -> Result<()> {
        if !self.shared.alive() {
            return Err(InputError::Closed);
        }
        self.shared
            .heartbeat_us
            .store(self.shared.micros(), Ordering::Release);
        Ok(())
    }
    pub fn stats(&self) -> CaptureStats {
        CaptureStats {
            received: self.shared.received.load(Ordering::Relaxed),
            ignored_injected: self.shared.ignored.load(Ordering::Relaxed),
            dropped_motion: self.shared.dropped.load(Ordering::Relaxed),
            coalesced: self.shared.coalesced.load(Ordering::Relaxed),
            callback_ns: self.shared.callback_ns.load(Ordering::Relaxed),
        }
    }
    fn motion_target(r: &Routing) -> Option<&Arc<crate::RemoteTarget>> {
        if r.actions.len() != 1 {
            return None;
        }
        match &r.actions[0] {
            crate::RouteAction::Send {
                target,
                kind: InputKind::Absolute(_),
            } => Some(target),
            _ => None,
        }
    }
    fn record(&mut self, r: &Routing) {
        for action in &r.actions {
            match action {
                crate::RouteAction::Entered(t) | crate::RouteAction::Send { target: t, .. } => {
                    self.delivered = Some(t.clone())
                }
                crate::RouteAction::ReleaseAll(_) => self.delivered = None,
                crate::RouteAction::CycleScreen { .. } => {}
                crate::RouteAction::Emergency => {}
            }
        }
    }
    pub fn receive(&mut self, timeout: Duration) -> Option<CaptureNotice> {
        if self.ended {
            return None;
        }
        if !self.shared.alive() {
            return Some(self.ended_notice());
        }
        let mut r = match self.pending.take() {
            Some(r) => r,
            None => match self
                .receiver
                .recv_timeout(timeout.min(Duration::from_millis(50)))
            {
                Ok(r) => r,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    return if self.shared.alive() {
                        None
                    } else {
                        Some(self.ended_notice())
                    };
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    self.shared.end(5);
                    return Some(self.ended_notice());
                }
            },
        };
        for _ in 0..256 {
            let Some(target) = Self::motion_target(&r).cloned() else {
                break;
            };
            match self.receiver.try_recv() {
                Ok(next) if Self::motion_target(&next).is_some_and(|t| t == &target) => {
                    r = next;
                    self.shared.coalesced.fetch_add(1, Ordering::Relaxed);
                }
                Ok(next) => {
                    self.pending = Some(next);
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if !self.shared.alive() {
            return Some(self.ended_notice());
        }
        self.record(&r);
        Some(CaptureNotice::Routing(r))
    }
    fn ended_notice(&mut self) -> CaptureNotice {
        self.ended = true;
        CaptureNotice::Ended {
            reason: self.shared.end_reason(),
            release: self.delivered.take(),
        }
    }
    /// Report why capture ended, including a reason recorded before stop().
    pub fn end_reason(&self) -> Option<CaptureEnd> {
        (self.shared.reason.load(Ordering::Acquire) != 0).then(|| self.shared.end_reason())
    }

    /// Stops suppression and returns the last delivered target that needs a reliable release.
    pub fn stop(&mut self) -> Option<Arc<crate::RemoteTarget>> {
        self.shared.end(1);
        unsafe {
            PostThreadMessageW(self.thread_id, STOP_MESSAGE, 0, 0);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.ended = true;
        self.delivered.take()
    }
}
impl Drop for NativeCapture {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_warps_only_while_suppressing_remote_motion() {
        let anchor = Point { x: 10, y: 20 };
        let position = Point { x: -40, y: 20 };
        let move_event = crate::CaptureEvent::Move(position);
        let relative = crate::CaptureEvent::Relative { dx: -4, dy: 2 };
        assert_eq!(
            warp_destination(CaptureMode::Observe, relative, true, true, anchor, position),
            None
        );
        assert_eq!(
            warp_destination(
                CaptureMode::RouteAndSuppress,
                move_event,
                false,
                true,
                anchor,
                position
            ),
            Some(anchor)
        );
        assert_eq!(
            warp_destination(
                CaptureMode::RouteAndSuppress,
                relative,
                true,
                true,
                anchor,
                position
            ),
            Some(anchor)
        );
        assert_eq!(
            warp_destination(
                CaptureMode::RouteAndSuppress,
                relative,
                true,
                false,
                anchor,
                position
            ),
            Some(position)
        );
        assert_eq!(
            warp_destination(
                CaptureMode::RouteAndSuppress,
                move_event,
                false,
                false,
                anchor,
                position
            ),
            None
        );
    }
}
