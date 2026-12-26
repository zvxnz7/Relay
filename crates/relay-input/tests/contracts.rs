use relay_input::{
    Assignment, Button, CaptureEvent, Display, DisplayId, InjectionBackend, InjectionConfig,
    InputError, InputEvent, InputKind, KeyCode, ManagedInjection, Modifiers, MonitorLayout,
    NormalizedPoint, Point, Rect, RemoteTarget, RouteAction, Router, RoutingConfig, Size, State,
};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

fn display(id: &str, x: i32, y: i32, width: u32, height: u32) -> Display {
    Display {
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
    }
}
fn assignment(local: &str, device: &str) -> Assignment {
    Assignment {
        local_display_id: local.into(),
        target: RemoteTarget {
            device_id: device.into(),
            display_id: "screen".into(),
            size: Size {
                width: 2560,
                height: 1440,
            },
        },
    }
}
fn router() -> Router {
    let layout = MonitorLayout::new(
        vec![
            display("local", 0, 0, 1920, 1080),
            display("left", -2560, 0, 2560, 1440),
            display("above", 0, -1440, 2560, 1440),
        ],
        vec![assignment("left", "linux"), assignment("above", "windows")],
    )
    .unwrap();
    Router::new(layout, RoutingConfig::default(), Point { x: 5, y: 30 }).unwrap()
}

#[test]
fn serialization_preserves_physical_identity_and_rejects_unknown_keys() {
    let events = [
        InputKind::Key {
            key: KeyCode::AltRight,
            state: State::Down,
        },
        InputKind::KeyRepeat(KeyCode::A),
        InputKind::Key {
            key: KeyCode::IntlBackslash,
            state: State::Up,
        },
        InputKind::Button {
            button: Button::Forward,
            state: State::Up,
        },
        InputKind::Absolute(NormalizedPoint { x: 65535, y: 0 }),
        InputKind::Relative { dx: -42, dy: 17 },
        InputKind::Scroll {
            vertical: 120,
            horizontal: -240,
        },
    ];
    for (i, kind) in events.into_iter().enumerate() {
        let event = InputEvent {
            sequence: i as u64,
            timestamp_us: i as u64,
            kind,
        };
        assert_eq!(
            serde_json::from_str::<InputEvent>(&serde_json::to_string(&event).unwrap()).unwrap(),
            event
        );
    }
    assert!(
        serde_json::from_str::<InputKind>(r#"{"Key":{"key":"Unknown","state":"Down"}}"#).is_err()
    );
    assert!(serde_json::from_str::<InputKind>(r#"{"Key":{"key":65535,"state":"Down"}}"#).is_err());
    assert_eq!(serde_json::to_string(&KeyCode::AltRight).unwrap(), "230");
    assert!(KeyCode::from_usage(0xffff).is_none());
    let modifiers = Modifiers::from_keys(|k| k == KeyCode::AltRight);
    assert!(modifiers.alt_gr && modifiers.alt);
    assert!(!modifiers.control);
}

#[test]
fn rapid_crossing_switches_targets_and_releases() {
    let mut r = router();
    for _ in 0..10 {
        assert!(
            !r.handle(CaptureEvent::Move(Point { x: -1, y: 30 }))
                .suppress_local
        );
        assert!(
            !r.handle(CaptureEvent::Move(Point { x: 1, y: 30 }))
                .suppress_local
        );
    }
    let enter = r.handle(CaptureEvent::Move(Point { x: -10, y: 30 }));
    assert!(matches!(&enter.actions[0], RouteAction::Entered(t) if t.device_id == "linux"));
    r.handle(CaptureEvent::Button {
        button: Button::Left,
        state: State::Down,
    });
    r.handle(CaptureEvent::Key {
        key: KeyCode::AltRight,
        state: State::Down,
    });
    let leave = r.handle(CaptureEvent::Move(Point { x: 20, y: 20 }));
    assert!(matches!(&leave.actions[0], RouteAction::ReleaseAll(t) if t.device_id == "linux"));
    let enter = r.handle(CaptureEvent::Move(Point { x: 20, y: -20 }));
    assert!(matches!(&enter.actions[0], RouteAction::Entered(t) if t.device_id == "windows"));
    assert!(
        r.handle(CaptureEvent::Button {
            button: Button::Left,
            state: State::Up
        })
        .actions
        .is_empty()
    );
    let up = r.handle(CaptureEvent::Key {
        key: KeyCode::AltRight,
        state: State::Up,
    });
    assert!(matches!(&up.actions[0], RouteAction::Send {
        target, kind: InputKind::Key { key: KeyCode::AltRight, state: State::Up }
    } if target.device_id == "windows"));
    assert!(matches!(&r.stop().actions[0], RouteAction::ReleaseAll(t) if t.device_id == "windows"));
}

#[test]
fn topology_change_disarms_and_invalid_assignments_fail() {
    let mut r = router();
    r.handle(CaptureEvent::Move(Point { x: -20, y: 30 }));
    let layout = MonitorLayout::new(vec![display("only", 0, 0, 800, 600)], vec![]).unwrap();
    assert!(matches!(
        r.replace_layout(layout).actions[0],
        RouteAction::ReleaseAll(_)
    ));
    assert!(!r.is_armed());
    assert!(
        MonitorLayout::new(
            vec![display("only", 0, 0, 800, 600)],
            vec![assignment("missing", "pc")]
        )
        .is_err()
    );
    assert!(
        MonitorLayout::new(
            vec![display("only", 0, 0, 800, 600)],
            vec![assignment("only", "a"), assignment("only", "b")]
        )
        .is_err()
    );
}

struct BlockingBackend {
    entered: Option<mpsc::Sender<()>>,
    gate: mpsc::Receiver<()>,
    log: Arc<Mutex<Vec<InputKind>>>,
}
impl InjectionBackend for BlockingBackend {
    fn inject(&mut self, kind: InputKind) -> relay_input::Result<()> {
        if let Some(entered) = self.entered.take() {
            entered.send(()).unwrap();
            self.gate.recv().unwrap();
        }
        self.log.lock().unwrap().push(kind);
        Ok(())
    }
}

#[test]
fn transition_overflow_aborts_and_releases_without_silent_loss() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel();
    let log = Arc::new(Mutex::new(Vec::new()));
    let worker = ManagedInjection::start(
        BlockingBackend {
            entered: Some(entered_tx),
            gate: gate_rx,
            log: log.clone(),
        },
        InjectionConfig::default(),
        1,
    )
    .unwrap();
    let key = |sequence, state| InputEvent {
        sequence,
        timestamp_us: sequence,
        kind: InputKind::Key {
            key: KeyCode::ControlLeft,
            state,
        },
    };
    worker.submit(key(1, State::Down)).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    worker
        .submit(InputEvent {
            sequence: 2,
            timestamp_us: 2,
            kind: InputKind::Absolute(Default::default()),
        })
        .unwrap();
    assert!(matches!(
        worker.submit(key(3, State::Up)),
        Err(InputError::Backpressure)
    ));
    gate_tx.send(()).unwrap();
    worker.close().unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            InputKind::Key {
                key: KeyCode::ControlLeft,
                state: State::Down
            },
            InputKind::Key {
                key: KeyCode::ControlLeft,
                state: State::Up
            },
        ]
    );
}

#[cfg(windows)]
#[test]
#[ignore = "explicitly starts passive hooks briefly on the interactive desktop"]
fn windows_passive_capture_expires() {
    use relay_input::platform::{CaptureEnd, CaptureNotice, CaptureOptions, NativeCapture};
    if std::env::var("RELAY_TEST_OBSERVE").as_deref() != Ok("1") {
        return;
    }
    let displays = relay_input::enumerate_displays().unwrap();
    let b = displays[0].bounds;
    let router = Router::new(
        MonitorLayout::new(displays, vec![]).unwrap(),
        RoutingConfig::default(),
        Point { x: b.x, y: b.y },
    )
    .unwrap();
    let mut capture = NativeCapture::start(
        router,
        CaptureOptions {
            lease_timeout: Duration::from_millis(150),
            ..Default::default()
        },
    )
    .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(CaptureNotice::Ended { reason, release }) =
            capture.receive(Duration::from_millis(50))
        {
            assert_eq!(reason, CaptureEnd::Timeout);
            assert!(release.is_none());
            break;
        }
        assert!(std::time::Instant::now() < deadline);
    }
    capture.stop();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a private Xvfb display and RELAY_TEST_X11_INPUT=1"]
fn x11_injection_and_feedback_filter_in_private_display() {
    use relay_input::platform::{CaptureOptions, NativeCapture, X11Injector};
    use relay_input::{denormalize, normalize};
    use x11rb::{
        connection::Connection,
        protocol::{
            Event,
            xproto::{ConnectionExt as _, CreateWindowAux, EventMask, InputFocus, WindowClass},
        },
    };
    if std::env::var("RELAY_TEST_X11_INPUT").as_deref() != Ok("1") {
        return;
    }
    // Refuse to move the pointer or focus a window on a real desktop.
    use std::{os::fd::AsRawFd, os::unix::net::UnixStream};
    let display = std::env::var("DISPLAY").expect("private DISPLAY is required");
    let number: u16 = display
        .strip_prefix(':')
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse().ok())
        .expect("a local Xvfb display is required");
    assert!(number >= 100, "use a dedicated high-numbered Xvfb display");
    let socket = UnixStream::connect(format!("/tmp/.X11-unix/X{number}")).unwrap();
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of_val(&credentials) as libc::socklen_t;
    let status = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut credentials as *mut _ as *mut libc::c_void,
            &mut length,
        )
    };
    assert_eq!(status, 0, "cannot verify the X server process");
    assert_eq!(
        credentials.uid,
        unsafe { libc::geteuid() },
        "Xvfb must be owned by this user"
    );
    let process = std::fs::read_to_string(format!("/proc/{}/comm", credentials.pid)).unwrap();
    assert!(
        process.trim().starts_with("Xvfb"),
        "refusing to inject into a non-Xvfb server"
    );
    drop(socket);
    let capabilities = relay_input::platform::capabilities();
    assert!(capabilities[0].capture && capabilities[0].injection);
    assert!(!capabilities[0].suppression);
    let displays = relay_input::enumerate_displays().unwrap();
    let d = displays[0].clone();
    let router = Router::new(
        MonitorLayout::new(displays, vec![]).unwrap(),
        RoutingConfig::default(),
        Point {
            x: d.bounds.x,
            y: d.bounds.y,
        },
    )
    .unwrap();
    let mut capture = NativeCapture::start(
        router,
        CaptureOptions {
            lease_timeout: Duration::from_secs(5),
            ..Default::default()
        },
    )
    .unwrap();
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        10,
        10,
        100,
        100,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().override_redirect(1).event_mask(
            EventMask::KEY_PRESS
                | EventMask::KEY_RELEASE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION,
        ),
    )
    .unwrap()
    .check()
    .unwrap();
    conn.map_window(window).unwrap().check().unwrap();
    conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
        .unwrap()
        .check()
        .unwrap();
    conn.flush().unwrap();
    let mut session = relay_input::InjectionSession::new(
        X11Injector::open(&d.id).unwrap(),
        InjectionConfig::default(),
    )
    .unwrap();
    let p = normalize(d.bounds, Point { x: 30, y: 30 }).unwrap();
    assert_eq!(denormalize(d.bounds, p).unwrap(), Point { x: 30, y: 30 });
    let kinds = [
        InputKind::Absolute(p),
        InputKind::Key {
            key: KeyCode::F24,
            state: State::Down,
        },
        InputKind::Key {
            key: KeyCode::F24,
            state: State::Up,
        },
        InputKind::Button {
            button: Button::Left,
            state: State::Down,
        },
        InputKind::Button {
            button: Button::Left,
            state: State::Up,
        },
        InputKind::Scroll {
            vertical: 120,
            horizontal: -120,
        },
    ];
    let started = std::time::Instant::now();
    for (i, kind) in kinds.into_iter().enumerate() {
        session
            .apply(InputEvent {
                sequence: i as u64,
                timestamp_us: i as u64,
                kind,
            })
            .unwrap();
    }
    let mut key_events = 0;
    let mut button_events = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline
        && (key_events < 2 || button_events < 6 || capture.stats().ignored_injected == 0)
    {
        while let Some(event) = conn.poll_for_event().unwrap() {
            match event {
                Event::KeyPress(_) | Event::KeyRelease(_) => key_events += 1,
                Event::ButtonPress(_) | Event::ButtonRelease(_) => button_events += 1,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(key_events, 2);
    assert_eq!(button_events, 6);
    assert!(
        capture.stats().ignored_injected > 0,
        "XTest feedback was not filtered"
    );
    let stats = session.stats();
    println!(
        "XTest smoke: {} operations, backend total {:?}, elapsed {:?}, filtered events {}",
        stats.injected,
        stats.total_processing,
        started.elapsed(),
        capture.stats().ignored_injected
    );
    session.close().unwrap();
    capture.stop();
    conn.destroy_window(window).unwrap().check().unwrap();
}
