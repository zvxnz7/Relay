use super::*;
#[cfg(windows)]
use relay_input::platform::WindowsInjector as Injector;
#[cfg(target_os = "linux")]
use relay_input::platform::X11Injector as Injector;
use relay_input::{
    GamepadCapture, GamepadState, InputEvent, ManagedInjection, MonitorLayout, Point, RemoteTarget,
    RouteAction, Router,
    platform::{CaptureEnd, CaptureMode, CaptureNotice, CaptureOptions, NativeCapture},
};
use relay_render::{ScaleMode, ViewInputRouter, Viewport, map_routing};

#[derive(Serialize, Deserialize)]
pub(super) enum Control {
    Pulse,
    Event(InputEvent),
    Release,
    Gamepad(Option<GamepadState>),
}
impl Control {
    /// Apply the controller's fixed mapping to both key presses and releases.
    fn map_keyboard(self, mapping: super::KeyboardMapping) -> Self {
        match self {
            Self::Event(event) => Self::Event(mapping.event(event)),
            other => other,
        }
    }
}
pub(super) fn authorize(host: bool, enabled: bool, gamepad: bool, msg: &Control) -> Result<()> {
    let allowed = match msg {
        Control::Pulse => true,
        Control::Event(_) | Control::Release => host && enabled,
        Control::Gamepad(_) => host && gamepad,
    };
    if !allowed {
        return Err("Unauthorized input".into());
    }
    Ok(())
}
pub(super) struct Context<'a> {
    pub local: &'a Display,
    pub displays: Vec<Display>,
    pub source: &'a Offer,
    pub req: &'a Request,
    pub enabled: bool,
    pub gamepad: bool,
    pub ready: tokio::sync::watch::Receiver<bool>,
    pub flow: Option<FlowHandle>,
    pub window_rx: mpsc::Receiver<Option<relay_input::InputKind>>,
}

// Preserve a native stop reason even if another branch ends the session at
// the same instant. An emergency must never turn into an automatic reconnect.
struct CaptureGuard<'a> {
    capture: Option<NativeCapture>,
    failed: &'a std::sync::atomic::AtomicBool,
}

impl Drop for CaptureGuard<'_> {
    fn drop(&mut self) {
        if let Some(capture) = &mut self.capture {
            capture.stop();
            if !matches!(
                capture.end_reason(),
                Some(CaptureEnd::Stopped | CaptureEnd::TopologyChanged)
            ) {
                self.failed
                    .store(true, std::sync::atomic::Ordering::Release);
            }
        }
    }
}

fn capture_ended(reason: CaptureEnd) -> Box<dyn std::error::Error + Send + Sync> {
    match reason {
        CaptureEnd::TopologyChanged => super::DisplayChanged.into(),
        other => InputStopped(format!("Input stopped: {other:?}")).into(),
    }
}

pub async fn drive(
    pair: Pair,
    context: Context<'_>,
    capture_failed: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    let Context {
        local,
        displays,
        source,
        req,
        enabled,
        gamepad,
        ready,
        flow,
        mut window_rx,
    } = context;
    let (mut tx, mut rx) = pair;
    let host = req.host;
    let inject = if enabled && host {
        Some(ManagedInjection::start(
            Injector::open(&local.id)?,
            Default::default(),
            512,
        )?)
    } else {
        None
    };
    let mut gamepad_host = if host && gamepad {
        Some(super::gamepad::Host::new()?)
    } else {
        None
    };
    let read = async {
        loop {
            let msg: Control = tokio::time::timeout(2 * SECOND, recv(&mut rx, 256))
                .await
                .map_err(|_| Interrupted)??;
            authorize(host, enabled, gamepad, &msg)?;
            match msg {
                Control::Pulse => {
                    if let Some(worker) = &inject {
                        worker.heartbeat()?;
                    }
                }
                Control::Event(event) => {
                    if let Some(worker) = &inject {
                        worker.submit(event)?;
                    }
                }
                Control::Release => {
                    if let Some(worker) = &inject {
                        worker.release_all()?;
                    }
                }
                Control::Gamepad(state) => {
                    gamepad_host
                        .as_mut()
                        .ok_or("Unauthorized gamepad")?
                        .submit(state)?;
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let write = async {
        let mut tick = tokio::time::interval(Duration::from_millis(3));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut pulse = Instant::now();
        let mut sequence = 0;
        let start = Instant::now();
        let mut capture = CaptureGuard {
            capture: None,
            failed: capture_failed,
        };
        let mut pad = (gamepad && !host).then(GamepadCapture::new);
        let mut last_pad = None;
        let mut pad_poll = Instant::now();
        let mut pad_sent = Instant::now();
        let mut routed: Option<(super::flow::Lease, mpsc::Receiver<Control>)> = None;
        let bounds = local.bounds;
        let size = relay_media::Size::new(source.width, source.height)?;
        let viewport = Viewport::new(
            video::coded(size)?,
            relay_media::Size::new(bounds.width, bounds.height)?,
            ScaleMode::Fit,
        )?;
        let initial = Point {
            x: bounds.x,
            y: bounds.y,
        };
        loop {
            // Wake on real input, retaining the timer for watchdogs and polling.
            // Keep the prefetched event ahead of the rest of its FIFO batch.
            let mut first_window = None;
            let mut first_route = None;
            let window_active = req.windowed && !host && enabled && *ready.borrow();
            tokio::select! {
                _ = tick.tick() => {},
                event = window_rx.recv(), if window_active => {
                    first_window=Some(event.ok_or_else(|| InputStopped("Window input stopped".into()))?);
                },
                message = async {
                    match routed.as_mut() {
                        Some((_, incoming)) => incoming.recv().await,
                        None => std::future::pending().await,
                    }
                } => { first_route=message; }
            }
            if pulse.elapsed() >= Duration::from_millis(250) {
                send(&mut tx, &Control::Pulse, 256).await?;
                pulse = Instant::now();
            }
            if *ready.borrow()
                && pad_poll.elapsed() >= Duration::from_millis(8)
                && let Some(capture) = &mut pad
            {
                pad_poll = Instant::now();
                let state = capture.poll()?;
                if state != last_pad
                    || (state.is_some() && pad_sent.elapsed() >= Duration::from_millis(250))
                {
                    tokio::time::timeout(
                        Duration::from_millis(500),
                        send(&mut tx, &Control::Gamepad(state), 256),
                    )
                    .await??;
                    last_pad = state;
                    pad_sent = Instant::now();
                }
            }
            if req.windowed && !host {
                if enabled && *ready.borrow() {
                    for _ in 0..64 {
                        let Some(kind) = first_window.take().or_else(|| window_rx.try_recv().ok())
                        else {
                            break;
                        };
                        sequence += 1;
                        let msg = kind
                            .map_or(Control::Release, |kind| {
                                Control::Event(InputEvent {
                                    sequence,
                                    timestamp_us: start.elapsed().as_micros() as u64,
                                    kind,
                                })
                            })
                            .map_keyboard(req.keyboard_mapping);
                        tokio::time::timeout(Duration::from_millis(500), send(&mut tx, &msg, 256))
                            .await??;
                    }
                }
                continue;
            }
            if let Some(flow) = flow
                .as_ref()
                .filter(|_| enabled && !host && routed.is_none() && *ready.borrow())
            {
                let target = RemoteTarget {
                    // The local display ID identifies this session inside the flow.
                    device_id: local.id.0.clone(),
                    display_id: source.display.clone(),
                    size,
                };
                routed = Some(flow.register(local.clone(), target)?);
            }
            if let Some((lease, incoming)) = &mut routed {
                if let Some(reason) = lease.reason() {
                    return Err(match reason {
                        super::flow::LeaseEnd::Stopped(reason) => InputStopped(reason).into(),
                        super::flow::LeaseEnd::LayoutChanged => super::DisplayChanged.into(),
                    });
                }
                if first_route.is_none() && incoming.is_closed() && incoming.is_empty() {
                    return Err(InputStopped("Input routing stopped".into()).into());
                }
                for _ in 0..64 {
                    let Some(message) = first_route.take().or_else(|| incoming.try_recv().ok())
                    else {
                        break;
                    };
                    let message = message.map_keyboard(req.keyboard_mapping);
                    tokio::time::timeout(Duration::from_millis(500), send(&mut tx, &message, 256))
                        .await??;
                }
            }
            if enabled && capture.capture.is_none() && (host || (flow.is_none() && *ready.borrow()))
            {
                let (router, mode) = if host {
                    // Local emergency chord only. Never transmit observed host events.
                    (
                        Router::new(
                            MonitorLayout::new(displays.clone(), vec![])?,
                            Default::default(),
                            initial,
                        )?,
                        CaptureMode::Observe,
                    )
                } else {
                    let target = RemoteTarget {
                        device_id: req.peer.clone(),
                        display_id: source.display.clone(),
                        size,
                    };
                    let mut view =
                        ViewInputRouter::new(displays.clone(), &local.id.0, target, initial)?;
                    view.set_viewport(bounds, viewport)?;
                    (view.into_native(), CaptureMode::RouteAndSuppress)
                };
                capture.capture = Some(NativeCapture::start(
                    router,
                    CaptureOptions {
                        mode,
                        ..Default::default()
                    },
                )?);
            }
            if let Some(c) = &mut capture.capture {
                if let Err(error) = c.heartbeat() {
                    return Err(c.end_reason().map_or_else(|| error.into(), capture_ended));
                }
                for _ in 0..64 {
                    let Some(notice) = c.receive(Duration::ZERO) else {
                        break;
                    };
                    let routing = match notice {
                        CaptureNotice::Ended { reason, .. } => return Err(capture_ended(reason)),
                        CaptureNotice::Routing(r) => r,
                    };
                    let routing = map_routing(routing, bounds, bounds, viewport)?;
                    for action in routing.actions {
                        let msg = match action {
                            RouteAction::Emergency => {
                                return Err(InputStopped("Emergency release".into()).into());
                            }
                            RouteAction::Send { kind, .. } if !host => {
                                sequence += 1;
                                Control::Event(InputEvent {
                                    sequence,
                                    timestamp_us: routing.timestamp_us,
                                    kind,
                                })
                            }
                            RouteAction::ReleaseAll(_) if !host => Control::Release,
                            _ => continue,
                        };
                        let msg = msg.map_keyboard(req.keyboard_mapping);
                        tokio::time::timeout(Duration::from_millis(500), send(&mut tx, &msg, 256))
                            .await??;
                    }
                }
            }
        }
    };
    tokio::select! {r=read=>r,r=write=>r}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_topology_changes_can_restart_input_capture() {
        let changed = capture_ended(CaptureEnd::TopologyChanged);
        assert!(changed.is::<super::super::DisplayChanged>());
        for reason in [
            CaptureEnd::Emergency,
            CaptureEnd::Stopped,
            CaptureEnd::Timeout,
            CaptureEnd::Backpressure,
            CaptureEnd::NativeFailure,
        ] {
            let error = capture_ended(reason);
            assert!(error.is::<InputStopped>());
            assert!(!super::super::retryable(None, error.as_ref()));
        }
    }
}
