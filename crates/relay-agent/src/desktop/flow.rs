//! A single native input hook routes all controller sessions. Rebuilding the
//! hook releases every remote key and button before changing the layout.
use super::{Display, Result, input::Control, video};
use relay_input::{
    Assignment, InputEvent, InputKind, MonitorLayout, Point, Rect, RemoteTarget, RouteAction,
    Router, Size, SwitchShortcut, denormalize,
    platform::{CaptureEnd, CaptureMode, CaptureNotice, CaptureOptions, NativeCapture},
};
use relay_render::{ScaleMode, Viewport};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LeaseEnd {
    Stopped(String),
    LayoutChanged,
}

#[derive(Clone)]
struct Entry {
    token: u64,
    local: Display,
    target: RemoteTarget,
    tx: mpsc::Sender<Control>,
    cancel: watch::Sender<Option<LeaseEnd>>,
    sequence: Arc<AtomicU64>,
}

#[derive(Default)]
struct Registry {
    revision: u64,
    next_token: u64,
    entries: HashMap<String, Entry>,
    shortcuts: Option<(SwitchShortcut, SwitchShortcut)>,
    screen_targets: HashSet<String>,
    screen_requests: VecDeque<(String, bool)>,
}

#[derive(Clone)]
pub struct FlowHandle {
    registry: Arc<Mutex<Registry>>,
    stopped: Arc<AtomicBool>,
}

/// Owns the sole native input hook for the controller application.
pub struct Flow {
    handle: FlowHandle,
    worker: Option<JoinHandle<()>>,
}

impl Flow {
    pub fn new() -> Result<Self> {
        let handle = FlowHandle {
            registry: Arc::new(Mutex::new(Registry::default())),
            stopped: Arc::new(AtomicBool::new(false)),
        };
        let worker_handle = handle.clone();
        let worker = thread::Builder::new()
            .name("relay-monitor-flow".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    drive(&worker_handle)
                }));
                let reason = match result {
                    Ok(Ok(())) => "Input flow stopped".to_owned(),
                    Ok(Err(e)) => e.to_string(),
                    Err(_) => "Input flow stopped unexpectedly".to_owned(),
                };
                worker_handle.stopped.store(true, Ordering::Release);
                worker_handle.cancel_all(&reason);
            })?;
        Ok(Self {
            handle,
            worker: Some(worker),
        })
    }

    pub fn handle(&self) -> FlowHandle {
        self.handle.clone()
    }

    pub fn is_stopped(&self) -> bool {
        self.handle.stopped.load(Ordering::Acquire)
    }

    /// Rebuild the input hook with the new shortcuts, releasing held input first.
    pub fn set_switch_shortcuts(
        &self,
        shortcuts: Option<(SwitchShortcut, SwitchShortcut)>,
    ) -> Result<()> {
        let mut registry = self
            .handle
            .registry
            .lock()
            .map_err(|_| "Input flow unavailable")?;
        if registry.shortcuts != shortcuts {
            registry.shortcuts = shortcuts;
            registry.revision = registry.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Reserve screen cycling for a local display with multiple shared screens.
    pub fn set_screen_switching(&self, display: &str, enabled: bool) -> Result<()> {
        let mut registry = self
            .handle
            .registry
            .lock()
            .map_err(|_| "Input flow unavailable")?;
        let changed = if enabled {
            registry.screen_targets.insert(display.into())
        } else {
            registry.screen_targets.remove(display)
        };
        if changed {
            registry.revision = registry.revision.wrapping_add(1);
        }
        Ok(())
    }

    pub fn take_screen_request(&self) -> Result<Option<(String, bool)>> {
        Ok(self
            .handle
            .registry
            .lock()
            .map_err(|_| "Input flow unavailable")?
            .screen_requests
            .pop_front())
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.handle.stopped.store(true, Ordering::Release);
        self.handle.cancel_all("Input flow stopped");
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) struct Lease {
    handle: FlowHandle,
    id: String,
    token: u64,
    cancel: watch::Receiver<Option<LeaseEnd>>,
}

impl Lease {
    pub(super) fn reason(&self) -> Option<LeaseEnd> {
        self.cancel.borrow().clone()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut registry = self
            .handle
            .registry
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if registry
            .entries
            .get(&self.id)
            .is_some_and(|e| e.token == self.token)
        {
            registry.entries.remove(&self.id);
            registry.revision = registry.revision.wrapping_add(1);
        }
    }
}

impl FlowHandle {
    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(super) fn register(
        &self,
        local: Display,
        target: RemoteTarget,
    ) -> Result<(Lease, mpsc::Receiver<Control>)> {
        let mut registry = self.registry.lock().map_err(|_| "Input flow unavailable")?;
        if self.stopped.load(Ordering::Acquire)
            || registry.entries.len() >= 16
            || registry.entries.contains_key(&local.id.0)
        {
            return Err("Input flow stopped or display already assigned".into());
        }
        registry.next_token = registry
            .next_token
            .checked_add(1)
            .ok_or("Input flow exhausted")?;
        let token = registry.next_token;
        let id = local.id.0.clone();
        let (tx, rx) = mpsc::channel(512);
        let (cancel, cancelled) = watch::channel(None);
        registry.entries.insert(
            id.clone(),
            Entry {
                token,
                local,
                target,
                tx,
                cancel,
                sequence: Arc::new(AtomicU64::new(0)),
            },
        );
        registry.revision = registry.revision.wrapping_add(1);
        Ok((
            Lease {
                handle: self.clone(),
                id,
                token,
                cancel: cancelled,
            },
            rx,
        ))
    }

    // Remove stale assignments before rebuilding the shared native hook.
    // Other sessions can continue once their current geometry is validated.
    fn invalidate_layout(&self, displays: &[Display]) -> bool {
        let mut registry = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        let before = registry.entries.len();
        registry.entries.retain(|_, entry| {
            let valid = displays.iter().any(|display| {
                display.id == entry.local.id
                    && display.name == entry.local.name
                    && display.size == entry.local.size
                    && display.bounds == entry.local.bounds
            });
            if !valid {
                let _ = entry.cancel.send(Some(LeaseEnd::LayoutChanged));
            }
            valid
        });
        let changed = registry.entries.len() != before;
        if changed {
            registry.revision = registry.revision.wrapping_add(1);
        }
        changed
    }

    fn invalidate_all_layout(&self) {
        let mut registry = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        for entry in registry.entries.values() {
            let _ = entry.cancel.send(Some(LeaseEnd::LayoutChanged));
        }
        registry.entries.clear();
        registry.revision = registry.revision.wrapping_add(1);
    }

    fn cancel_all(&self, reason: &str) {
        let mut registry = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        for entry in registry.entries.values() {
            let _ = entry
                .cancel
                .send(Some(LeaseEnd::Stopped(reason.to_owned())));
        }
        registry.entries.clear();
        registry.revision = registry.revision.wrapping_add(1);
    }
}

#[derive(Clone, Copy)]
struct Mapping {
    bounds: Rect,
    viewport: Viewport,
}

fn layout(displays: Vec<Display>, entries: &[Entry]) -> Result<(Router, HashMap<String, Mapping>)> {
    let first = displays.first().ok_or("No physical displays")?.bounds;
    let assignments = entries
        .iter()
        .map(|e| Assignment {
            local_display_id: e.local.id.0.clone(),
            target: e.target.clone(),
        })
        .collect();
    let mut router = Router::new(
        MonitorLayout::new(displays.clone(), assignments)?,
        Default::default(),
        Point {
            x: first.x,
            y: first.y,
        },
    )?;
    let mut mappings = HashMap::new();
    for entry in entries {
        let local = displays
            .iter()
            .find(|d| d.id == entry.local.id)
            .filter(|d| d.bounds == entry.local.bounds)
            .ok_or("Display layout changed")?;
        let bounds = local.bounds;
        let viewport = Viewport::new(
            video::coded(entry.target.size)?,
            Size::new(bounds.width, bounds.height)?,
            ScaleMode::Fit,
        )?;
        let dest = viewport.destination;
        router.restrict_to_region(
            &local.id.0,
            Rect {
                x: bounds
                    .x
                    .checked_add(dest.x)
                    .ok_or("Display coordinate overflow")?,
                y: bounds
                    .y
                    .checked_add(dest.y)
                    .ok_or("Display coordinate overflow")?,
                width: dest.width,
                height: dest.height,
            },
        )?;
        mappings.insert(entry.target.device_id.clone(), Mapping { bounds, viewport });
    }
    Ok((router, mappings))
}

fn dispatch(
    routing: relay_input::Routing,
    entries: &HashMap<String, Entry>,
    mappings: &HashMap<String, Mapping>,
    handle: &FlowHandle,
) -> Result<()> {
    for action in routing.actions {
        let (id, message) = match action {
            RouteAction::Entered(_) => continue,
            RouteAction::Emergency => return Err("Emergency input release".into()),
            RouteAction::CycleScreen { target, forward } => {
                let mut registry = handle
                    .registry
                    .lock()
                    .map_err(|_| "Input flow unavailable")?;
                if registry.screen_targets.contains(&target.device_id)
                    && registry.screen_requests.len() < 16
                {
                    registry
                        .screen_requests
                        .push_back((target.device_id.clone(), forward));
                }
                continue;
            }
            RouteAction::ReleaseAll(target) => (target.device_id.clone(), Control::Release),
            RouteAction::Send { target, kind } => {
                let id = target.device_id.clone();
                let entry = entries.get(&id).ok_or("Input target disappeared")?;
                let mapping = mappings.get(&id).ok_or("Input mapping disappeared")?;
                let kind = match kind {
                    InputKind::Absolute(point) => {
                        let physical = denormalize(mapping.bounds, point)?;
                        let local = Point {
                            x: physical.x.saturating_sub(mapping.bounds.x),
                            y: physical.y.saturating_sub(mapping.bounds.y),
                        };
                        let Some(remote) = mapping.viewport.map(local)? else {
                            continue;
                        };
                        InputKind::Absolute(remote)
                    }
                    other => other,
                };
                let sequence = entry.sequence.fetch_add(1, Ordering::Relaxed) + 1;
                (
                    id,
                    Control::Event(InputEvent {
                        sequence,
                        timestamp_us: routing.timestamp_us,
                        kind,
                    }),
                )
            }
        };
        entries
            .get(&id)
            .ok_or("Input target disappeared")?
            .tx
            .try_send(message)
            .map_err(|_| "Input queue unavailable; releasing control")?;
    }
    Ok(())
}

fn drive(handle: &FlowHandle) -> Result<()> {
    let mut revision = u64::MAX;
    let mut capture: Option<NativeCapture> = None;
    let mut entries = HashMap::<String, Entry>::new();
    let mut mappings = HashMap::new();
    'worker: while !handle.stopped.load(Ordering::Acquire) {
        let snapshot = {
            let registry = handle
                .registry
                .lock()
                .map_err(|_| "Input flow unavailable")?;
            (registry.revision != revision).then(|| {
                (
                    registry.revision,
                    registry.entries.clone(),
                    registry.shortcuts,
                    registry.screen_targets.clone(),
                )
            })
        };
        if let Some((new_revision, new_entries, shortcuts, screen_targets)) = snapshot {
            // Stop suppression before replacing the native hook. Preserve an
            // emergency that raced the registry change.
            let previous_reason = capture.take().and_then(|mut old| {
                old.stop();
                old.end_reason()
            });
            for entry in entries.values() {
                let _ = entry.tx.try_send(Control::Release);
            }
            match previous_reason {
                Some(CaptureEnd::TopologyChanged) => {
                    handle.invalidate_all_layout();
                    entries.clear();
                    mappings.clear();
                    continue 'worker;
                }
                Some(CaptureEnd::Stopped) | None => {}
                Some(reason) => return Err(format!("Input flow ended: {reason:?}").into()),
            }
            entries = new_entries;
            revision = new_revision;
            if !entries.is_empty() {
                let displays = match relay_input::enumerate_displays() {
                    Ok(displays) => displays,
                    Err(error) => {
                        tracing::warn!(%error, "Could not enumerate displays for input routing");
                        Vec::new()
                    }
                };
                if handle.invalidate_layout(&displays) {
                    entries.clear();
                    mappings.clear();
                    continue;
                }
                if handle
                    .registry
                    .lock()
                    .map_err(|_| "Input flow unavailable")?
                    .revision
                    != revision
                {
                    continue;
                }
                let values: Vec<_> = entries.values().cloned().collect();
                let (mut router, new_mappings) = layout(displays, &values)?;
                router.set_screen_switch_targets(screen_targets);
                if let Some((next, previous)) = shortcuts {
                    router.set_switch_shortcuts(next, previous);
                }
                mappings = new_mappings;
                capture = Some(NativeCapture::start(
                    router,
                    CaptureOptions {
                        mode: CaptureMode::RouteAndSuppress,
                        ..Default::default()
                    },
                )?);
            }
        }
        if let Some(capture) = &mut capture {
            if let Err(error) = capture.heartbeat() {
                if capture.end_reason() == Some(CaptureEnd::TopologyChanged) {
                    handle.invalidate_all_layout();
                    continue 'worker;
                }
                return Err(error.into());
            }
            // Block only for the first notice. A mouse movement or release wakes
            // this worker immediately instead of waiting behind a fixed sleep.
            for index in 0..128 {
                let wait = if index == 0 {
                    Duration::from_millis(3)
                } else {
                    Duration::ZERO
                };
                match capture.receive(wait) {
                    Some(CaptureNotice::Routing(routing)) => {
                        dispatch(routing, &entries, &mappings, handle)?
                    }
                    Some(CaptureNotice::Ended {
                        reason: CaptureEnd::TopologyChanged,
                        ..
                    }) => {
                        handle.invalidate_all_layout();
                        continue 'worker;
                    }
                    Some(CaptureNotice::Ended { reason, .. }) => {
                        return Err(format!("Input flow ended: {reason:?}").into());
                    }
                    None => break,
                }
            }
        }
        if capture.is_none() {
            thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_input::{CaptureEvent, DisplayId};

    fn display(id: &str, x: i32) -> Display {
        Display {
            id: DisplayId(id.into()),
            name: id.into(),
            size: Size::new(200, 100).unwrap(),
            bounds: Rect {
                x,
                y: 0,
                width: 200,
                height: 100,
            },
            refresh_hz: None,
            adapter: "test".into(),
        }
    }

    fn handle() -> FlowHandle {
        FlowHandle {
            registry: Arc::new(Mutex::new(Registry::default())),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    fn target(id: &str) -> RemoteTarget {
        RemoteTarget {
            device_id: id.into(),
            display_id: "remote".into(),
            size: Size::new(100, 100).unwrap(),
        }
    }

    #[test]
    fn routes_between_assigned_displays_and_releases_the_previous_target() {
        let flow = handle();
        let displays = vec![
            display("left", -200),
            display("local", 0),
            display("right", 200),
        ];
        let (left, mut left_rx) = flow.register(displays[0].clone(), target("left")).unwrap();
        let (_right, mut right_rx) = flow.register(displays[2].clone(), target("right")).unwrap();
        assert!(flow.register(displays[0].clone(), target("left")).is_err());
        let entries = flow.registry.lock().unwrap().entries.clone();
        let (mut router, mappings) =
            layout(displays, &entries.values().cloned().collect::<Vec<_>>()).unwrap();
        router.handle(CaptureEvent::Move(Point { x: 20, y: 50 }));
        let enter = router.handle(CaptureEvent::Move(Point { x: -100, y: 50 }));
        dispatch(enter, &entries, &mappings, &flow).unwrap();
        assert!(matches!(left_rx.try_recv(), Ok(Control::Event(_))));
        let cross = router.handle(CaptureEvent::Move(Point { x: 300, y: 50 }));
        dispatch(cross, &entries, &mappings, &flow).unwrap();
        assert!(matches!(left_rx.try_recv(), Ok(Control::Release)));
        assert!(matches!(right_rx.try_recv(), Ok(Control::Event(_))));
        drop(left);
        assert!(flow.register(display("left", -200), target("left")).is_ok());
    }

    #[test]
    fn changed_displays_release_only_stale_leases_before_rebuild() {
        let flow = handle();
        let left = display("left", -200);
        let right = display("right", 200);
        let (left_lease, _) = flow.register(left.clone(), target("left")).unwrap();
        let (right_lease, _) = flow.register(right.clone(), target("right")).unwrap();
        let mut changed = left;
        changed.bounds.width = 300;
        changed.size.width = 300;
        assert!(flow.invalidate_layout(&[changed, right.clone()]));
        assert_eq!(left_lease.reason(), Some(LeaseEnd::LayoutChanged));
        assert_eq!(right_lease.reason(), None);
        assert!(
            flow.register(display("left", -200), target("new-left"))
                .is_ok()
        );
        assert!(!flow.invalidate_layout(&[display("left", -200), right]));
    }

    #[test]
    fn native_topology_change_invalidates_all_leases_for_rebuild() {
        let flow = handle();
        let (left, _) = flow
            .register(display("left", -200), target("left"))
            .unwrap();
        let (right, _) = flow
            .register(display("right", 200), target("right"))
            .unwrap();
        flow.invalidate_all_layout();
        assert_eq!(left.reason(), Some(LeaseEnd::LayoutChanged));
        assert_eq!(right.reason(), Some(LeaseEnd::LayoutChanged));
        assert!(!flow.is_stopped());
        assert!(
            flow.register(display("left", -200), target("new-left"))
                .is_ok()
        );
    }

    #[test]
    fn cancellation_reaches_all_leases_and_prevents_reuse_after_stop() {
        let flow = handle();
        let (lease, _) = flow
            .register(display("left", -200), target("left"))
            .unwrap();
        flow.cancel_all("emergency");
        assert_eq!(lease.reason(), Some(LeaseEnd::Stopped("emergency".into())));
        flow.stopped.store(true, Ordering::Release);
        assert!(
            flow.register(display("right", 200), target("right"))
                .is_err()
        );
    }
}
