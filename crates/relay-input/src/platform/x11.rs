use super::{CaptureEnd, CaptureMode, CaptureNotice, CaptureOptions, CaptureStats};
use crate::{
    Button, CaptureEvent, DisplayId, InjectionBackend, InputError, InputKind, KeyCode, Point, Rect,
    RemoteTarget, Result, Router, Routing, State, denormalize, enumerate_displays,
};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use std::{
    collections::HashSet,
    os::fd::AsRawFd,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event, randr,
        xinput::{self, ConnectionExt as _, XIEventMask},
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

fn native(error: impl std::fmt::Display) -> InputError {
    InputError::Native(format!("X11: {error}"))
}

fn connect() -> Result<(RustConnection, u32)> {
    let (conn, screen) = x11rb::connect(None).map_err(native)?;
    let root = conn.setup().roots[screen].root;
    Ok((conn, root))
}

pub(super) fn probe() -> (bool, bool) {
    if crate::enumerate_displays().is_err() {
        return (false, false);
    }
    let Ok((conn, _)) = connect() else {
        return (false, false);
    };
    let capture = conn
        .xinput_xi_query_version(2, 2)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .is_some_and(|version| (version.major_version, version.minor_version) >= (2, 1));
    let injection = conn
        .xtest_get_version(2, 2)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .is_some();
    (capture, injection)
}

/// XTest injection on an authorized X11 desktop. Xwayland is unsupported.
pub struct X11Injector {
    conn: RustConnection,
    root: u32,
    id: DisplayId,
    display: Rect,
    last_topology_check: Instant,
    vertical_remainder: i32,
    horizontal_remainder: i32,
}

impl X11Injector {
    pub fn open(id: &DisplayId) -> Result<Self> {
        let display = enumerate_displays()
            .map_err(native)?
            .into_iter()
            .find(|d| &d.id == id)
            .ok_or_else(|| InputError::Invalid("display is disconnected".into()))?
            .bounds;
        let (conn, root) = connect()?;
        conn.xtest_get_version(2, 2)
            .map_err(native)?
            .reply()
            .map_err(native)?;
        Ok(Self {
            conn,
            root,
            id: id.clone(),
            display,
            last_topology_check: Instant::now(),
            vertical_remainder: 0,
            horizontal_remainder: 0,
        })
    }
    fn fake(&self, event: u8, detail: u8, root: u32, x: i16, y: i16) -> Result<()> {
        self.conn
            .xtest_fake_input(event, detail, 0, root, x, y, 0)
            .map_err(native)?
            .check()
            .map_err(native)
    }
    fn button(&self, code: u8, state: State) -> Result<()> {
        self.fake(
            if state == State::Down {
                xproto::BUTTON_PRESS_EVENT
            } else {
                xproto::BUTTON_RELEASE_EVENT
            },
            code,
            self.root,
            0,
            0,
        )
    }
    fn scroll(&self, units: i32, positive: u8, negative: u8) -> Result<()> {
        let code = if units > 0 { positive } else { negative };
        for _ in 0..units.unsigned_abs() / 120 {
            self.button(code, State::Down)?;
            self.button(code, State::Up)?;
        }
        Ok(())
    }
}

impl InjectionBackend for X11Injector {
    fn inject(&mut self, kind: InputKind) -> Result<()> {
        kind.validate()?;
        match kind {
            InputKind::Key { key, state } => {
                // Xorg's evdev keycodes are Linux input codes plus eight.
                let code = u8::try_from(key.codes().2 + 8).map_err(native)?;
                self.fake(
                    if state == State::Down {
                        xproto::KEY_PRESS_EVENT
                    } else {
                        xproto::KEY_RELEASE_EVENT
                    },
                    code,
                    self.root,
                    0,
                    0,
                )
            }
            InputKind::KeyRepeat(key) => {
                let code = u8::try_from(key.codes().2 + 8).map_err(native)?;
                self.fake(xproto::KEY_PRESS_EVENT, code, self.root, 0, 0)
            }
            InputKind::Button { button, state } => self.button(
                match button {
                    Button::Left => 1,
                    Button::Middle => 2,
                    Button::Right => 3,
                    Button::Back => 8,
                    Button::Forward => 9,
                },
                state,
            ),
            InputKind::Absolute(p) => {
                if self.last_topology_check.elapsed() >= Duration::from_millis(500) {
                    self.last_topology_check = Instant::now();
                    let current = enumerate_displays()
                        .map_err(native)?
                        .into_iter()
                        .find(|d| d.id == self.id);
                    if current.is_none_or(|d| d.bounds != self.display) {
                        return Err(native(
                            "display topology changed; reopen the injection session",
                        ));
                    }
                }
                let point = denormalize(self.display, p)?;
                let x = i16::try_from(point.x).map_err(native)?;
                let y = i16::try_from(point.y).map_err(native)?;
                self.fake(xproto::MOTION_NOTIFY_EVENT, 0, self.root, x, y)
            }
            InputKind::Relative { dx, dy } => {
                self.fake(xproto::MOTION_NOTIFY_EVENT, 1, 0, dx as i16, dy as i16)
            }
            InputKind::Scroll {
                vertical,
                horizontal,
            } => {
                self.vertical_remainder += vertical;
                self.horizontal_remainder += horizontal;
                self.scroll(self.vertical_remainder, 4, 5)?;
                self.scroll(self.horizontal_remainder, 7, 6)?;
                self.vertical_remainder %= 120;
                self.horizontal_remainder %= 120;
                Ok(())
            }
        }
    }
}

struct Shared {
    reason: AtomicU8,
    start: Instant,
    heartbeat: AtomicU64,
    lease: Duration,
    received: AtomicU64,
    ignored: AtomicU64,
    dropped: AtomicU64,
    coalesced: AtomicU64,
    processing: AtomicU64,
}
impl Shared {
    fn micros(&self) -> u64 {
        self.start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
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
            .saturating_sub(self.heartbeat.load(Ordering::Acquire))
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

fn route(router: &mut Router, event: CaptureEvent, sender: &Sender<Routing>, shared: &Shared) {
    let start = Instant::now();
    let sequence = shared.received.fetch_add(1, Ordering::Relaxed) + 1;
    let mut routing = router.handle(event);
    if !router.is_armed() {
        shared.end(2);
        return;
    }
    routing.sequence = sequence;
    routing.timestamp_us = shared.micros();
    routing.suppress_local = false;
    if !routing.actions.is_empty() {
        let motion = routing.actions.iter().all(|a| {
            matches!(
                a,
                crate::RouteAction::Send {
                    kind: InputKind::Absolute(_),
                    ..
                }
            )
        });
        match sender.try_send(routing) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) if motion => {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => shared.end(4),
        }
    }
    shared.processing.fetch_add(
        start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64,
        Ordering::Relaxed,
    );
}

fn observe(
    mut router: Router,
    sender: Sender<Routing>,
    shared: &Shared,
    ready: std::sync::mpsc::Sender<Result<()>>,
) {
    let setup = (|| -> Result<_> {
        let displays = enumerate_displays().map_err(native)?;
        let mut current: Vec<_> = displays
            .iter()
            .map(|d| (d.bounds.x, d.bounds.y, d.bounds.width, d.bounds.height))
            .collect();
        let mut expected: Vec<_> = router
            .display_bounds()
            .map(|r| (r.x, r.y, r.width, r.height))
            .collect();
        current.sort_unstable();
        expected.sort_unstable();
        if current != expected {
            return Err(native("display topology changed; enumerate again"));
        }
        let (conn, root) = connect()?;
        let version = conn
            .xinput_xi_query_version(2, 2)
            .map_err(native)?
            .reply()
            .map_err(native)?;
        if (version.major_version, version.minor_version) < (2, 1) {
            return Err(native("XInput 2.1 or later required"));
        }
        let devices = conn
            .xinput_xi_query_device(0u16)
            .map_err(native)?
            .reply()
            .map_err(native)?;
        let synthetic: HashSet<_> = devices
            .infos
            .iter()
            .filter(|d| {
                String::from_utf8_lossy(&d.name)
                    .to_ascii_lowercase()
                    .contains("xtest")
            })
            .map(|d| d.deviceid)
            .collect();
        let mask = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_KEY_RELEASE
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE
            | XIEventMask::RAW_MOTION;
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: 1,
                mask: vec![mask],
            }],
        )
        .map_err(native)?
        .check()
        .map_err(native)?;
        randr::select_input(
            &conn,
            root,
            randr::NotifyMask::SCREEN_CHANGE
                | randr::NotifyMask::CRTC_CHANGE
                | randr::NotifyMask::OUTPUT_CHANGE,
        )
        .map_err(native)?
        .check()
        .map_err(native)?;
        let pointer = conn
            .query_pointer(root)
            .map_err(native)?
            .reply()
            .map_err(native)?;
        router.rebase(Point {
            x: i32::from(pointer.root_x),
            y: i32::from(pointer.root_y),
        });
        let keys = conn
            .query_keymap()
            .map_err(native)?
            .reply()
            .map_err(native)?
            .keys;
        router.seed_modifiers(|k| {
            let code = usize::from(k.codes().2 + 8);
            keys.get(code / 8)
                .is_some_and(|b| b & (1 << (code % 8)) != 0)
        });
        Ok((conn, root, synthetic))
    })();
    let (conn, root, synthetic) = match setup {
        Ok(v) => {
            if ready.send(Ok(())).is_err() {
                return;
            }
            v
        }
        Err(e) => {
            shared.end(5);
            let _ = ready.send(Err(e));
            return;
        }
    };
    let mut pending_motion = false;
    let mut last_motion = Instant::now() - Duration::from_millis(4);
    let flush_motion = |router: &mut Router| -> Result<()> {
        let p = conn
            .query_pointer(root)
            .map_err(native)?
            .reply()
            .map_err(native)?;
        route(
            router,
            CaptureEvent::Move(Point {
                x: i32::from(p.root_x),
                y: i32::from(p.root_y),
            }),
            &sender,
            shared,
        );
        Ok(())
    };
    while shared.alive() {
        let event = match conn.poll_for_event() {
            Ok(e) => e,
            Err(_) => {
                shared.end(5);
                break;
            }
        };
        let idle = event.is_none();
        if let Some(event) = event {
            let source = match &event {
                Event::XinputRawKeyPress(e) | Event::XinputRawKeyRelease(e) => Some(e.sourceid),
                Event::XinputRawButtonPress(e)
                | Event::XinputRawButtonRelease(e)
                | Event::XinputRawMotion(e) => Some(e.sourceid),
                _ => None,
            };
            if source.is_some_and(|id| synthetic.contains(&id)) {
                shared.ignored.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if matches!(event, Event::XinputRawMotion(_)) {
                if pending_motion {
                    shared.coalesced.fetch_add(1, Ordering::Relaxed);
                }
                pending_motion = true;
                if last_motion.elapsed() < Duration::from_millis(4) {
                    continue;
                }
            } else {
                if pending_motion {
                    if flush_motion(&mut router).is_err() {
                        shared.end(5);
                        break;
                    }
                    pending_motion = false;
                    last_motion = Instant::now();
                }
                let input = match event {
                    Event::XinputRawKeyPress(e) | Event::XinputRawKeyRelease(e) => {
                        let state = if e.event_type == xinput::RAW_KEY_PRESS_EVENT {
                            State::Down
                        } else {
                            State::Up
                        };
                        e.detail
                            .checked_sub(8)
                            .and_then(|n| u16::try_from(n).ok())
                            .and_then(KeyCode::from_evdev)
                            .map(|key| CaptureEvent::Key { key, state })
                    }
                    Event::XinputRawButtonPress(e) | Event::XinputRawButtonRelease(e) => {
                        let state = if e.event_type == xinput::RAW_BUTTON_PRESS_EVENT {
                            State::Down
                        } else {
                            State::Up
                        };
                        match e.detail {
                            1 => Some(CaptureEvent::Button {
                                button: Button::Left,
                                state,
                            }),
                            2 => Some(CaptureEvent::Button {
                                button: Button::Middle,
                                state,
                            }),
                            3 => Some(CaptureEvent::Button {
                                button: Button::Right,
                                state,
                            }),
                            8 => Some(CaptureEvent::Button {
                                button: Button::Back,
                                state,
                            }),
                            9 => Some(CaptureEvent::Button {
                                button: Button::Forward,
                                state,
                            }),
                            4..=7 if state == State::Down => Some(CaptureEvent::Scroll {
                                vertical: match e.detail {
                                    4 => 120,
                                    5 => -120,
                                    _ => 0,
                                },
                                horizontal: match e.detail {
                                    6 => -120,
                                    7 => 120,
                                    _ => 0,
                                },
                            }),
                            _ => None,
                        }
                    }
                    Event::RandrNotify(_) | Event::RandrScreenChangeNotify(_) => {
                        shared.end(6);
                        None
                    }
                    Event::Error(_) => {
                        shared.end(5);
                        None
                    }
                    _ => None,
                };
                if let Some(input) = input {
                    route(&mut router, input, &sender, shared);
                }
                continue;
            }
        }
        if pending_motion && last_motion.elapsed() >= Duration::from_millis(4) {
            if flush_motion(&mut router).is_err() {
                shared.end(5);
                break;
            }
            pending_motion = false;
            last_motion = Instant::now();
        }
        if idle {
            let mut fd = libc::pollfd {
                fd: conn.stream().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            unsafe {
                libc::poll(&mut fd, 1, if pending_motion { 4 } else { 20 });
            }
        }
    }
}

/// Passive XInput2 observation. X11 global suppression is intentionally unsupported.
pub struct X11Capture {
    receiver: Receiver<Routing>,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    delivered: Option<Arc<RemoteTarget>>,
    ended: bool,
}
impl X11Capture {
    pub fn start(router: Router, options: CaptureOptions) -> Result<Self> {
        options.validate()?;
        if options.mode != CaptureMode::Observe {
            return Err(InputError::Unsupported(
                "X11 global suppression is unavailable".into(),
            ));
        }
        let (sender, receiver) = bounded(options.queue_capacity);
        let shared = Arc::new(Shared {
            reason: AtomicU8::new(0),
            start: Instant::now(),
            heartbeat: AtomicU64::new(0),
            lease: options.lease_timeout,
            received: AtomicU64::new(0),
            ignored: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            coalesced: AtomicU64::new(0),
            processing: AtomicU64::new(0),
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("relay-xinput-observe".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    observe(router, sender, &state, tx)
                }));
                if result.is_err() {
                    state.end(5);
                }
            })
            .map_err(native)?;
        match rx.recv().map_err(native)? {
            Ok(()) => Ok(Self {
                receiver,
                shared,
                worker: Some(worker),
                delivered: None,
                ended: false,
            }),
            Err(e) => {
                let _ = worker.join();
                Err(e)
            }
        }
    }
    pub fn heartbeat(&self) -> Result<()> {
        if !self.shared.alive() {
            return Err(InputError::Closed);
        }
        self.shared
            .heartbeat
            .store(self.shared.micros(), Ordering::Release);
        Ok(())
    }
    pub fn stats(&self) -> CaptureStats {
        CaptureStats {
            received: self.shared.received.load(Ordering::Relaxed),
            ignored_injected: self.shared.ignored.load(Ordering::Relaxed),
            dropped_motion: self.shared.dropped.load(Ordering::Relaxed),
            coalesced: self.shared.coalesced.load(Ordering::Relaxed),
            callback_ns: self.shared.processing.load(Ordering::Relaxed),
        }
    }
    pub fn receive(&mut self, timeout: Duration) -> Option<CaptureNotice> {
        if self.ended {
            return None;
        }
        if self.shared.alive() {
            match self
                .receiver
                .recv_timeout(timeout.min(Duration::from_millis(50)))
            {
                Ok(r) if self.shared.alive() => {
                    for a in &r.actions {
                        match a {
                            crate::RouteAction::Entered(t)
                            | crate::RouteAction::Send { target: t, .. } => {
                                self.delivered = Some(t.clone())
                            }
                            crate::RouteAction::ReleaseAll(_) => self.delivered = None,
                            crate::RouteAction::CycleScreen { .. } => {}
                            crate::RouteAction::Emergency => {}
                        }
                    }
                    return Some(CaptureNotice::Routing(r));
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) if self.shared.alive() => {
                    return None;
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => self.shared.end(5),
                _ => {}
            }
        }
        self.ended = true;
        Some(CaptureNotice::Ended {
            reason: self.shared.end_reason(),
            release: self.delivered.take(),
        })
    }
    /// Report why capture ended, including a reason recorded before stop().
    pub fn end_reason(&self) -> Option<CaptureEnd> {
        (self.shared.reason.load(Ordering::Acquire) != 0).then(|| self.shared.end_reason())
    }

    pub fn stop(&mut self) -> Option<Arc<RemoteTarget>> {
        self.shared.end(1);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.ended = true;
        self.delivered.take()
    }
}
impl Drop for X11Capture {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.stop();
        }
    }
}
