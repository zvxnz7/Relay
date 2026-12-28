use relay_input::{
    Assignment, CaptureEvent, Display, DisplayId, InjectionBackend, InjectionConfig,
    InjectionSession, InputKind, KeyCode, MonitorLayout, Point, Rect, RemoteTarget, Router,
    RoutingConfig, Size, State, denormalize, enumerate_displays, normalize,
    platform::{self, CaptureMode, CaptureNotice, CaptureOptions},
};
use std::{
    error::Error,
    fs,
    hint::black_box,
    time::{Duration, Instant},
};

type DemoResult<T> = Result<T, Box<dyn Error>>;

fn synthetic() -> Result<Router, relay_input::InputError> {
    let display = |id: &str, x, y, width, height| Display {
        id: DisplayId(id.into()),
        name: id.into(),
        size: Size { width, height },
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        refresh_hz: None,
        adapter: "synthetic".into(),
    };
    let layout = MonitorLayout::new(
        vec![
            display("local", 0, 0, 1920, 1080),
            display("remote", -2560, 0, 2560, 1440),
            display("above", 0, -1440, 2560, 1440),
        ],
        vec![
            Assignment {
                local_display_id: "remote".into(),
                target: RemoteTarget {
                    device_id: "workstation".into(),
                    display_id: "display-1".into(),
                    size: Size {
                        width: 1920,
                        height: 1080,
                    },
                },
            },
            Assignment {
                local_display_id: "above".into(),
                target: RemoteTarget {
                    device_id: "laptop".into(),
                    display_id: "display-2".into(),
                    size: Size {
                        width: 2560,
                        height: 1440,
                    },
                },
            },
        ],
    )?;
    Router::new(layout, RoutingConfig::default(), Point { x: 10, y: 100 })
}

fn state(router: &Router, actions: &relay_input::Routing) {
    let target = router
        .active_target()
        .map(|t| t.device_id.as_str())
        .unwrap_or("local");
    let transitions = actions
        .actions
        .iter()
        .filter_map(|a| match a {
            relay_input::RouteAction::Entered(t) => Some(format!("entered {}", t.device_id)),
            relay_input::RouteAction::ReleaseAll(t) => Some(format!("released {}", t.device_id)),
            relay_input::RouteAction::Emergency => Some("emergency release".into()),
            relay_input::RouteAction::CycleScreen { .. } => Some("cycle screen".into()),
            relay_input::RouteAction::Send { .. } => None,
        })
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        "position {},{} | target {target} | {transitions} | suppress {}",
        router.position().x,
        router.position().y,
        actions.suppress_local
    );
}

fn simulate() -> DemoResult<()> {
    let mut router = synthetic()?;
    for event in [
        CaptureEvent::Move(Point { x: -1, y: 100 }),
        CaptureEvent::Move(Point { x: -10, y: 100 }),
        CaptureEvent::Key {
            key: KeyCode::ShiftLeft,
            state: State::Down,
        },
        CaptureEvent::Move(Point { x: 10, y: 100 }),
        CaptureEvent::Key {
            key: KeyCode::ShiftLeft,
            state: State::Up,
        },
        CaptureEvent::Move(Point { x: 10, y: -10 }),
    ] {
        let out = router.handle(event);
        state(&router, &out);
    }
    let out = router.disconnect("laptop");
    state(&router, &out);
    for key in [
        KeyCode::ControlLeft,
        KeyCode::AltLeft,
        KeyCode::ShiftLeft,
        KeyCode::F12,
    ] {
        let out = router.handle(CaptureEvent::Key {
            key,
            state: State::Down,
        });
        if !router.is_armed() {
            state(&router, &out);
        }
    }
    Ok(())
}

fn benchmark(n: usize) -> DemoResult<()> {
    if !(100..=1_000_000).contains(&n) {
        return Err("sample count must be 100..=1000000".into());
    }
    let mut router = synthetic()?;
    router.handle(CaptureEvent::Move(Point { x: -100, y: 100 }));
    let mut samples = Vec::with_capacity(n);
    let start = Instant::now();
    for i in 0..n {
        let t = Instant::now();
        black_box(router.handle(CaptureEvent::Move(Point {
            x: -100 - (i % 100) as i32,
            y: 100,
        })));
        samples.push(t.elapsed().as_nanos());
    }
    let elapsed = start.elapsed();
    samples.sort_unstable();
    println!(
        "Synthetic routing | {n} events | {:.0} events/s | p50 {} ns | p95 {} ns | p99 {} ns",
        n as f64 / elapsed.as_secs_f64(),
        samples[n / 2],
        samples[n * 95 / 100],
        samples[n * 99 / 100]
    );
    struct Sink;
    impl InjectionBackend for Sink {
        fn inject(&mut self, _: InputKind) -> relay_input::Result<()> {
            Ok(())
        }
    }
    let mut session = InjectionSession::new(
        Sink,
        InjectionConfig {
            max_events_per_second: 100_000,
            ..Default::default()
        },
    )?;
    let start = Instant::now();
    for i in 0..n {
        // Release the rate window in batches for a deterministic, bounded benchmark.
        if i != 0 && i % 50_000 == 0 {
            session.close()?;
            session = InjectionSession::new(
                Sink,
                InjectionConfig {
                    max_events_per_second: 100_000,
                    ..Default::default()
                },
            )?;
        }
        session.apply(relay_input::InputEvent {
            sequence: i as u64,
            timestamp_us: i as u64,
            kind: InputKind::Absolute(relay_input::NormalizedPoint { x: i as u16, y: 0 }),
        })?;
    }
    println!(
        "Synthetic injection validation | {:.0} events/s",
        n as f64 / start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn capture(path: &str, seconds: u64, mode: CaptureMode) -> DemoResult<()> {
    if !(1..=10).contains(&seconds) {
        return Err("capture duration must be 1..=10 seconds".into());
    }
    let assignments: Vec<Assignment> = serde_json::from_slice(&fs::read(path)?)?;
    let displays = enumerate_displays()?;
    let first = displays.first().ok_or("no displays")?.bounds;
    let router = Router::new(
        MonitorLayout::new(displays, assignments)?,
        RoutingConfig::default(),
        Point {
            x: first.x,
            y: first.y,
        },
    )?;
    println!("Starting {mode:?} for {seconds}s. Emergency release is Ctrl+Alt+Shift+F12.");
    if mode == CaptureMode::RouteAndSuppress {
        println!("Local input will be suppressed on assigned monitors. No remote input is sent.");
        std::thread::sleep(Duration::from_secs(2));
    }
    let mut session = platform::NativeCapture::start(
        router,
        CaptureOptions {
            mode,
            ..Default::default()
        },
    )?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        session.heartbeat()?;
        match session.receive(Duration::from_millis(25)) {
            Some(CaptureNotice::Routing(r)) => {
                for action in r.actions {
                    match action {
                        relay_input::RouteAction::Entered(t) => println!("Entered {}", t.device_id),
                        relay_input::RouteAction::ReleaseAll(t) => {
                            println!("Released {}", t.device_id)
                        }
                        _ => {}
                    }
                }
            }
            Some(CaptureNotice::Ended { reason, .. }) => {
                println!("Capture ended {reason:?}");
                break;
            }
            None => {}
        }
    }
    let _ = session.stop();
    println!("Capture statistics {:?}", session.stats());
    Ok(())
}

fn map_point(path: &str, point: Point) -> DemoResult<()> {
    let assignments: Vec<Assignment> = serde_json::from_slice(&fs::read(path)?)?;
    let layout = MonitorLayout::new(enumerate_displays()?, assignments)?;
    let display = layout.at(point).ok_or("point is outside the desktop")?;
    if let Some(target) = layout.target(&display.id.0) {
        let normalized = normalize(display.bounds, point)?;
        let remote = denormalize(
            Rect {
                x: 0,
                y: 0,
                width: target.size.width,
                height: target.size.height,
            },
            normalized,
        )?;
        println!(
            "{} -> {}/{} | normalized {},{} | remote {},{}",
            display.id.0,
            target.device_id,
            target.display_id,
            normalized.x,
            normalized.y,
            remote.x,
            remote.y
        );
    } else {
        println!("{} | local {},{}", display.id.0, point.x, point.y);
    }
    Ok(())
}

#[cfg(windows)]
mod test_window {
    use super::*;
    use std::{
        mem::zeroed,
        ptr::null_mut,
        sync::atomic::{AtomicBool, Ordering},
    };
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::COLOR_WINDOW,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetFocus, VK_F24, VK_RETURN},
            WindowsAndMessaging::*,
        },
    };
    static REQUEST: AtomicBool = AtomicBool::new(false);
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    unsafe extern "system" fn wnd(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_KEYDOWN if w == usize::from(VK_RETURN) && l & (1 << 30) == 0 => {
                REQUEST.store(true, Ordering::Release);
                0
            }
            WM_KEYDOWN if w == usize::from(VK_F24) => {
                unsafe {
                    SetWindowTextW(
                        hwnd,
                        wide("Relay input test passed - close this window").as_ptr(),
                    );
                }
                0
            }
            WM_TIMER => {
                unsafe {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
        }
    }
    pub fn run() -> DemoResult<()> {
        let display = enumerate_displays()?
            .first()
            .ok_or("no display")?
            .id
            .clone();
        let config = InjectionConfig {
            lease_timeout: Duration::from_secs(30),
            ..Default::default()
        };
        let mut injector =
            InjectionSession::new(platform::WindowsInjector::open(&display)?, config)?;
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wide("RelayInputIsolatedTestWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd),
                hInstance: instance,
                hbrBackground: (COLOR_WINDOW as usize + 1) as _,
                lpszClassName: class.as_ptr(),
                ..zeroed()
            };
            if RegisterClassW(&wc) == 0 {
                return Err("RegisterClassW failed".into());
            }
            let title =
                wide("Relay test - click this window and press Enter to test F24 (15 seconds)");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                200,
                null_mut(),
                null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err("CreateWindowExW failed".into());
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(hwnd, 1, 15_000, None);
            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                if REQUEST.swap(false, Ordering::AcqRel) {
                    if GetForegroundWindow() != hwnd || GetFocus() != hwnd {
                        eprintln!("Focus changed. Injection cancelled.");
                        continue;
                    }
                    for (sequence, state) in [(1, State::Down), (2, State::Up)] {
                        injector.apply(relay_input::InputEvent {
                            sequence,
                            timestamp_us: sequence,
                            kind: InputKind::Key {
                                key: KeyCode::F24,
                                state,
                            },
                        })?;
                    }
                    println!("Sent F24 to the focused test window.");
                }
            }
        }
        injector.close()?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod test_window {
    use super::*;
    use x11rb::{
        connection::Connection,
        protocol::{
            Event,
            xproto::{ConnectionExt as _, *},
        },
        wrapper::ConnectionExt as _,
    };
    pub fn run() -> DemoResult<()> {
        let displays = enumerate_displays()?;
        let id = &displays.first().ok_or("no display")?.id;
        let config = InjectionConfig {
            lease_timeout: Duration::from_secs(30),
            ..Default::default()
        };
        let mut injector = InjectionSession::new(platform::X11Injector::open(id)?, config)?;
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id()?;
        let gc = conn.generate_id()?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            40,
            40,
            640,
            160,
            1,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(0xffffff)
                .event_mask(
                    EventMask::EXPOSURE | EventMask::KEY_PRESS | EventMask::STRUCTURE_NOTIFY,
                ),
        )?
        .check()?;
        conn.create_gc(gc, window, &CreateGCAux::new().foreground(0))?
            .check()?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"Relay input test",
        )?;
        conn.map_window(window)?.check()?;
        conn.flush()?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            match conn.poll_for_event()? {
                Some(Event::Expose(_)) => {
                    conn.image_text8(
                        window,
                        gc,
                        15,
                        35,
                        b"Click this window and press Enter to test F24.",
                    )?;
                    conn.flush()?;
                }
                Some(Event::KeyPress(e)) if e.event == window && e.detail == 36 => {
                    if conn.get_input_focus()?.reply()?.focus != window {
                        continue;
                    }
                    for (sequence, state) in [(1, State::Down), (2, State::Up)] {
                        injector.apply(relay_input::InputEvent {
                            sequence,
                            timestamp_us: sequence,
                            kind: InputKind::Key {
                                key: KeyCode::F24,
                                state,
                            },
                        })?;
                    }
                    println!("Sent F24 to the focused test window.");
                    break;
                }
                Some(Event::DestroyNotify(_)) => break,
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        let _ = conn.destroy_window(window);
        let _ = conn.flush();
        injector.close()?;
        Ok(())
    }
}

fn run() -> DemoResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") => {
            for d in enumerate_displays()? {
                println!(
                    "{} | {} | {}x{} at {},{} | {:?}",
                    d.id.0,
                    d.name,
                    d.size.width,
                    d.size.height,
                    d.bounds.x,
                    d.bounds.y,
                    d.refresh_hz
                );
            }
        }
        Some("capabilities") => {
            for c in platform::capabilities() {
                println!("{c:?}");
            }
        }
        Some("simulate") => simulate()?,
        Some("map") if args.len() == 4 => map_point(
            &args[1],
            Point {
                x: args[2].parse()?,
                y: args[3].parse()?,
            },
        )?,
        Some("bench") => benchmark(
            args.get(1)
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(100_000),
        )?,
        Some("observe") if args.len() == 3 => {
            capture(&args[1], args[2].parse()?, CaptureMode::Observe)?
        }
        Some("suppress") if args.len() == 4 && args[3] == "--activate" => {
            capture(&args[1], args[2].parse()?, CaptureMode::RouteAndSuppress)?
        }
        Some("window-test") if args.get(1).is_some_and(|s| s == "--activate") => {
            test_window::run()?
        }
        _ => println!(
            "Commands: list | capabilities | simulate | map <assignments.json> <x> <y> | bench [count] | observe <assignments.json> <1-10 seconds> | suppress <assignments.json> <1-10 seconds> --activate | window-test --activate"
        ),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("relay-input-demo: {e}");
        std::process::exit(1);
    }
}
