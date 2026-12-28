use crate::{
    Button, InputError, InputKind, KeyCode, Modifiers, MonitorLayout, Point, Rect, RemoteTarget,
    Result, State, normalize,
};
use smallvec::SmallVec;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Local physical input. Injected input must be identified by the platform adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureEvent {
    Move(Point),
    Relative { dx: i32, dy: i32 },
    Key { key: KeyCode, state: State },
    Button { button: Button, state: State },
    Scroll { vertical: i32, horizontal: i32 },
    Injected,
}

/// ReleaseAll must travel reliably and invoke the target's injection-session release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteAction {
    Entered(Arc<RemoteTarget>),
    Send {
        target: Arc<RemoteTarget>,
        kind: InputKind,
    },
    ReleaseAll(Arc<RemoteTarget>),
    CycleScreen {
        target: Arc<RemoteTarget>,
        forward: bool,
    },
    Emergency,
}

#[derive(Clone, Debug, Default)]
pub struct Routing {
    /// Assigned by native capture. Pure callers may supply their own sequence and clock.
    pub sequence: u64,
    pub timestamp_us: u64,
    /// The native adapter may honor this only in explicitly enabled suppression mode.
    pub suppress_local: bool,
    pub actions: SmallVec<[RouteAction; 3]>,
}

#[derive(Clone, Copy, Debug)]
pub struct RoutingConfig {
    /// Pixels past the entry edge required before taking remote control.
    pub entry_hysteresis: u32,
    pub emergency_key: KeyCode,
    pub emergency_modifiers: Modifiers,
}

/// A physical function-key shortcut. AltGr is deliberately excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchShortcut {
    pub key: KeyCode,
    pub shift: bool,
}

impl SwitchShortcut {
    fn matches(self, key: KeyCode, modifiers: Modifiers) -> bool {
        self.key == key
            && modifiers.control
            && modifiers.alt
            && modifiers.shift == self.shift
            && !modifiers.meta
            && !modifiers.alt_gr
    }
}

impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            entry_hysteresis: 4,
            emergency_key: KeyCode::F12,
            emergency_modifiers: Modifiers {
                control: true,
                alt: true,
                shift: true,
                ..Modifiers::default()
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Right,
    Top,
    Bottom,
    Inside,
}

fn entry_edge(r: Rect, previous: Point) -> Edge {
    let right = i64::from(r.x) + i64::from(r.width);
    let bottom = i64::from(r.y) + i64::from(r.height);
    if previous.x < r.x {
        Edge::Left
    } else if i64::from(previous.x) >= right {
        Edge::Right
    } else if previous.y < r.y {
        Edge::Top
    } else if i64::from(previous.y) >= bottom {
        Edge::Bottom
    } else {
        Edge::Inside
    }
}

fn past_edge(r: Rect, p: Point, edge: Edge, distance: u32) -> bool {
    let x = i64::from(p.x) - i64::from(r.x);
    let y = i64::from(p.y) - i64::from(r.y);
    let right = i64::from(r.width) - 1 - x;
    let bottom = i64::from(r.height) - 1 - y;
    let d = i64::from(distance);
    match edge {
        Edge::Left => x >= d.min(i64::from(r.width - 1)),
        Edge::Right => right >= d.min(i64::from(r.width - 1)),
        Edge::Top => y >= d.min(i64::from(r.height - 1)),
        Edge::Bottom => bottom >= d.min(i64::from(r.height - 1)),
        Edge::Inside => {
            x.min(right) >= d.min(i64::from((r.width - 1) / 2))
                && y.min(bottom) >= d.min(i64::from((r.height - 1) / 2))
        }
    }
}

/// Pure routing state. No OS calls, networking, or persistent event storage.
pub struct Router {
    layout: MonitorLayout,
    targets: Vec<Option<Arc<RemoteTarget>>>,
    config: RoutingConfig,
    position: Point,
    active: Option<usize>,
    pending: Option<(usize, Edge)>,
    unavailable: HashSet<String>,
    regions: HashMap<String, Rect>,
    physical_keys: [bool; 256],
    passed_keys: [bool; 256],
    swallowed_keys: [bool; 256],
    remote_keys: [bool; 256],
    passed_buttons: [bool; 5],
    swallowed_buttons: [bool; 5],
    remote_buttons: [bool; 5],
    switch_shortcuts: Option<(SwitchShortcut, SwitchShortcut)>,
    screen_switch_targets: HashSet<String>,
    armed: bool,
}

impl Router {
    pub fn new(layout: MonitorLayout, config: RoutingConfig, initial: Point) -> Result<Self> {
        if config.entry_hysteresis > 128 || config.emergency_key.is_modifier() {
            return Err(InputError::Invalid(
                "invalid routing or emergency shortcut configuration".into(),
            ));
        }
        let position = layout
            .nearest(initial)
            .ok_or_else(|| InputError::Invalid("no displays".into()))?;
        let targets = layout
            .displays()
            .iter()
            .map(|d| layout.target(&d.id.0).cloned().map(Arc::new))
            .collect();
        Ok(Self {
            layout,
            targets,
            config,
            position,
            active: None,
            pending: None,
            unavailable: HashSet::new(),
            regions: HashMap::new(),
            physical_keys: [false; 256],
            passed_keys: [false; 256],
            swallowed_keys: [false; 256],
            remote_keys: [false; 256],
            passed_buttons: [false; 5],
            swallowed_buttons: [false; 5],
            remote_buttons: [false; 5],
            switch_shortcuts: None,
            screen_switch_targets: HashSet::new(),
            armed: true,
        })
    }

    pub fn position(&self) -> Point {
        self.position
    }
    pub(crate) fn display_bounds(&self) -> impl Iterator<Item = Rect> + '_ {
        self.layout.displays().iter().map(|d| d.bounds)
    }
    pub(crate) fn rebase(&mut self, point: Point) {
        if self.active.is_none()
            && let Some(point) = self.layout.nearest(point)
        {
            self.position = point;
        }
    }
    pub fn is_armed(&self) -> bool {
        self.armed
    }
    pub fn active_target(&self) -> Option<&RemoteTarget> {
        self.active.and_then(|i| self.targets[i].as_deref())
    }

    /// Configure switching between assigned displays. The emergency chord remains fixed.
    pub fn set_switch_shortcuts(&mut self, next: SwitchShortcut, previous: SwitchShortcut) {
        self.switch_shortcuts = Some((next, previous));
    }

    /// Enable screen cycling only for local displays with an authorized screen list.
    pub fn set_screen_switch_targets(&mut self, targets: HashSet<String>) {
        self.screen_switch_targets = targets;
    }

    fn switch_target(&mut self, forward: bool, out: &mut Routing) {
        let mut displays: Vec<_> = self
            .layout
            .displays()
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                self.targets[*i]
                    .as_ref()
                    .is_some_and(|target| !self.unavailable.contains(&target.device_id))
            })
            .collect();
        displays.sort_by_key(|(_, display)| (display.bounds.x, display.bounds.y, &display.id.0));
        if displays.is_empty() || (displays.len() == 1 && self.active.is_some()) {
            return;
        }
        let current = self
            .active
            .and_then(|active| displays.iter().position(|(i, _)| *i == active));
        let index = match (current, forward) {
            (Some(i), true) => (i + 1) % displays.len(),
            (Some(i), false) => (i + displays.len() - 1) % displays.len(),
            (None, true) => 0,
            (None, false) => displays.len() - 1,
        };
        let display = displays[index].1;
        let region = self
            .regions
            .get(&display.id.0)
            .copied()
            .unwrap_or(display.bounds);
        let point = Point {
            x: region.x.saturating_add((region.width / 2) as i32),
            y: region.y.saturating_add((region.height / 2) as i32),
        };
        // The switching chord must never be mirrored to the new remote desktop.
        let keys = self.physical_keys;
        for &key in KeyCode::ALL {
            if key.is_modifier() {
                self.physical_keys[key as usize] = false;
            }
        }
        self.pending = None;
        self.movement(point, out);
        self.physical_keys = keys;
    }

    /// Restrict an assigned monitor to a physical-pixel subregion before
    /// starting capture. Stop and rebuild the router when the region moves.
    pub fn restrict_to_region(&mut self, display_id: &str, region: Rect) -> Result<()> {
        if self.active.is_some() || !self.armed {
            return Err(InputError::Invalid("routing must be idle and armed".into()));
        }
        let display = self
            .layout
            .displays()
            .iter()
            .find(|d| d.id.0 == display_id)
            .filter(|_| self.layout.target(display_id).is_some())
            .ok_or_else(|| InputError::Invalid("region requires an assigned display".into()))?;
        let right = i64::from(region.x) + i64::from(region.width) - 1;
        let bottom = i64::from(region.y) + i64::from(region.height) - 1;
        if region.width == 0
            || region.height == 0
            || right > i64::from(i32::MAX)
            || bottom > i64::from(i32::MAX)
            || !crate::geometry::contains(
                display.bounds,
                Point {
                    x: region.x,
                    y: region.y,
                },
            )
            || !crate::geometry::contains(
                display.bounds,
                Point {
                    x: right as i32,
                    y: bottom as i32,
                },
            )
        {
            return Err(InputError::Invalid(
                "region must lie within the assigned display".into(),
            ));
        }
        self.pending = None;
        self.regions.insert(display_id.into(), region);
        Ok(())
    }

    /// Seed only currently held modifiers when a native session starts.
    pub fn seed_modifiers(&mut self, held: impl Fn(KeyCode) -> bool) {
        for &key in KeyCode::ALL {
            if key.is_modifier() && held(key) {
                self.physical_keys[key as usize] = true;
                self.passed_keys[key as usize] = true;
            }
        }
    }

    fn release(&mut self, out: &mut Routing) {
        if let Some(i) = self.active.take() {
            out.actions.push(RouteAction::ReleaseAll(
                self.targets[i].as_ref().unwrap().clone(),
            ));
        }
        self.remote_keys.fill(false);
        self.remote_buttons.fill(false);
        self.pending = None;
    }

    /// Stop routing immediately. Deliver returned releases over the reliable control path.
    pub fn stop(&mut self) -> Routing {
        let mut out = Routing::default();
        self.release(&mut out);
        self.armed = false;
        out
    }

    /// Disconnecting a target releases it and keeps its assignments local.
    pub fn disconnect(&mut self, device_id: &str) -> Routing {
        self.unavailable.insert(device_id.to_owned());
        let mut out = Routing::default();
        if self
            .active_target()
            .is_some_and(|t| t.device_id == device_id)
        {
            self.release(&mut out);
        }
        out
    }

    /// Rebuild after a display topology change. The caller must explicitly re-arm.
    pub fn replace_layout(&mut self, layout: MonitorLayout) -> Routing {
        let out = self.stop();
        self.targets = layout
            .displays()
            .iter()
            .map(|d| layout.target(&d.id.0).cloned().map(Arc::new))
            .collect();
        self.layout = layout;
        self.regions.clear();
        out
    }

    fn send(&self, out: &mut Routing, kind: InputKind) {
        if let Some(i) = self.active {
            out.actions.push(RouteAction::Send {
                target: self.targets[i].as_ref().unwrap().clone(),
                kind,
            });
        }
    }

    fn movement(&mut self, point: Point, out: &mut Routing) {
        let previous = self.position;
        let Some(point) = self.layout.nearest(point) else {
            return;
        };
        self.position = point;
        let candidate = self
            .layout
            .displays()
            .iter()
            .position(|d| crate::geometry::contains(d.bounds, point))
            .filter(|&i| {
                self.targets[i]
                    .as_ref()
                    .is_some_and(|t| !self.unavailable.contains(&t.device_id))
                    && self
                        .regions
                        .get(&self.layout.displays()[i].id.0)
                        .is_none_or(|region| crate::geometry::contains(*region, point))
            });
        if candidate != self.active {
            match candidate {
                None => self.release(out),
                Some(i) => {
                    let display = &self.layout.displays()[i];
                    let rect = self
                        .regions
                        .get(&display.id.0)
                        .copied()
                        .unwrap_or(display.bounds);
                    let edge = match self.pending {
                        Some((n, edge)) if n == i => edge,
                        _ => {
                            let edge = entry_edge(rect, previous);
                            self.pending = Some((i, edge));
                            edge
                        }
                    };
                    // Both displays are already controlled. Cross their seam
                    // promptly while retaining a one-pixel guard against jitter.
                    let distance = if self.active.is_some() {
                        self.config.entry_hysteresis.min(1)
                    } else {
                        self.config.entry_hysteresis
                    };
                    if past_edge(rect, point, edge, distance) {
                        self.release(out);
                        self.active = Some(i);
                        out.actions.push(RouteAction::Entered(
                            self.targets[i].as_ref().unwrap().clone(),
                        ));
                        // Mirror held modifiers into the new session. Their local
                        // key-up must still be passed through if the down was local.
                        for &key in KeyCode::ALL {
                            let n = key as usize;
                            if key.is_modifier() && self.physical_keys[n] {
                                self.remote_keys[n] = true;
                                self.send(
                                    out,
                                    InputKind::Key {
                                        key,
                                        state: State::Down,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        } else {
            self.pending = None;
        }
        if let Some(i) = self.active {
            // Until a neighboring remote passes its entry threshold, keep the old edge.
            let rect = self.layout.displays()[i].bounds;
            if let Ok(p) = normalize(rect, point) {
                self.send(out, InputKind::Absolute(p));
            }
            out.suppress_local = true;
        }
    }

    pub fn handle(&mut self, event: CaptureEvent) -> Routing {
        let mut out = Routing::default();
        if !self.armed {
            return out;
        }
        match event {
            CaptureEvent::Injected => {}
            CaptureEvent::Move(p) => self.movement(p, &mut out),
            CaptureEvent::Relative { dx, dy } => {
                let p = Point {
                    x: self.position.x.saturating_add(dx),
                    y: self.position.y.saturating_add(dy),
                };
                self.movement(p, &mut out);
            }
            CaptureEvent::Key { key, state } => {
                let n = key as usize;
                self.physical_keys[n] = state == State::Down;
                if key == self.config.emergency_key && state == State::Down {
                    let mods = Modifiers::from_keys(|k| self.physical_keys[k as usize]);
                    let req = self.config.emergency_modifiers;
                    if (!req.control || mods.control)
                        && (!req.alt || mods.alt)
                        && (!req.shift || mods.shift)
                        && (!req.meta || mods.meta)
                        && (!req.alt_gr || mods.alt_gr)
                    {
                        self.release(&mut out);
                        self.armed = false;
                        out.actions.push(RouteAction::Emergency);
                        return out;
                    }
                }
                if state == State::Down && matches!(key, KeyCode::PageUp | KeyCode::PageDown) {
                    let mods = Modifiers::from_keys(|k| self.physical_keys[k as usize]);
                    if mods.control
                        && mods.alt
                        && !mods.shift
                        && !mods.meta
                        && !mods.alt_gr
                        && let Some(target) = self.active_target()
                        && self.screen_switch_targets.contains(&target.device_id)
                    {
                        let target = self.targets[self.active.expect("active target")]
                            .as_ref()
                            .unwrap()
                            .clone();
                        out.suppress_local = true;
                        if !self.swallowed_keys[n] {
                            self.swallowed_keys[n] = true;
                            out.actions.push(RouteAction::CycleScreen {
                                target,
                                forward: key == KeyCode::PageDown,
                            });
                        }
                        return out;
                    }
                }
                if state == State::Down
                    && let Some((next, previous)) = self.switch_shortcuts
                {
                    let mods = Modifiers::from_keys(|k| self.physical_keys[k as usize]);
                    let direction = if next.matches(key, mods) {
                        Some(true)
                    } else if previous.matches(key, mods) {
                        Some(false)
                    } else {
                        None
                    };
                    if let Some(forward) = direction {
                        out.suppress_local = true;
                        if !self.swallowed_keys[n] {
                            self.swallowed_keys[n] = true;
                            self.switch_target(forward, &mut out);
                        }
                        return out;
                    }
                }
                match state {
                    State::Down if self.active.is_some() => {
                        out.suppress_local = true;
                        if !self.passed_keys[n] && !self.swallowed_keys[n] {
                            self.swallowed_keys[n] = true;
                            self.remote_keys[n] = true;
                            self.send(&mut out, InputKind::Key { key, state });
                        } else if self.remote_keys[n] && !key.is_modifier() {
                            self.send(&mut out, InputKind::KeyRepeat(key));
                        }
                    }
                    State::Down => {
                        self.passed_keys[n] = true;
                    }
                    State::Up if self.swallowed_keys[n] => {
                        self.swallowed_keys[n] = false;
                        out.suppress_local = true;
                        if self.remote_keys[n] {
                            self.remote_keys[n] = false;
                            self.send(&mut out, InputKind::Key { key, state });
                        }
                    }
                    State::Up => {
                        self.passed_keys[n] = false;
                        if self.remote_keys[n] {
                            self.remote_keys[n] = false;
                            self.send(&mut out, InputKind::Key { key, state });
                        }
                    }
                }
            }
            CaptureEvent::Button { button, state } => {
                let n = button as usize;
                match state {
                    State::Down if self.active.is_some() => {
                        out.suppress_local = true;
                        if !self.passed_buttons[n] && !self.swallowed_buttons[n] {
                            self.swallowed_buttons[n] = true;
                            self.remote_buttons[n] = true;
                            self.send(&mut out, InputKind::Button { button, state });
                        }
                    }
                    State::Down => {
                        self.passed_buttons[n] = true;
                    }
                    State::Up if self.swallowed_buttons[n] => {
                        self.swallowed_buttons[n] = false;
                        out.suppress_local = true;
                        if self.remote_buttons[n] {
                            self.remote_buttons[n] = false;
                            self.send(&mut out, InputKind::Button { button, state });
                        }
                    }
                    State::Up => {
                        self.passed_buttons[n] = false;
                    }
                }
            }
            CaptureEvent::Scroll {
                vertical,
                horizontal,
            } if self.active.is_some() => {
                out.suppress_local = true;
                let kind = InputKind::Scroll {
                    vertical,
                    horizontal,
                };
                if kind.validate().is_ok() {
                    self.send(&mut out, kind);
                }
            }
            CaptureEvent::Scroll { .. } => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Assignment, Size, geometry::test_display};
    fn router() -> Router {
        let target = RemoteTarget {
            device_id: "pc".into(),
            display_id: "screen".into(),
            size: Size {
                width: 2560,
                height: 1440,
            },
        };
        let layout = MonitorLayout::new(
            vec![
                test_display("local", 0, 0, 100, 100),
                test_display("remote", -200, 0, 200, 150),
            ],
            vec![Assignment {
                local_display_id: "remote".into(),
                target,
            }],
        )
        .unwrap();
        Router::new(layout, RoutingConfig::default(), Point { x: 1, y: 20 }).unwrap()
    }
    fn key(key: KeyCode, state: State) -> CaptureEvent {
        CaptureEvent::Key { key, state }
    }
    #[test]
    fn screen_cycle_is_reserved_only_for_enabled_remote_targets() {
        let mut router = router();
        router.handle(CaptureEvent::Move(Point { x: -20, y: 20 }));
        router.handle(key(KeyCode::ControlLeft, State::Down));
        router.handle(key(KeyCode::AltLeft, State::Down));
        let ordinary = router.handle(key(KeyCode::PageDown, State::Down));
        assert!(
            ordinary
                .actions
                .iter()
                .any(|a| matches!(a, RouteAction::Send { .. }))
        );
        router.handle(key(KeyCode::PageDown, State::Up));
        router.set_screen_switch_targets(["pc".to_owned()].into_iter().collect());
        let cycle = router.handle(key(KeyCode::PageDown, State::Down));
        assert!(cycle.suppress_local);
        assert!(
            matches!(&cycle.actions[..], [RouteAction::CycleScreen { target, forward: true }] if target.device_id == "pc")
        );
        assert!(
            router
                .handle(key(KeyCode::PageDown, State::Down))
                .actions
                .is_empty()
        );
        assert!(
            router
                .handle(key(KeyCode::PageDown, State::Up))
                .suppress_local
        );
        let back = router.handle(key(KeyCode::PageUp, State::Down));
        assert!(matches!(
            &back.actions[..],
            [RouteAction::CycleScreen { forward: false, .. }]
        ));
    }
    #[test]
    fn hysteresis_mapping_and_return_release() {
        let mut r = router();
        assert!(
            !r.handle(CaptureEvent::Move(Point { x: -1, y: 20 }))
                .suppress_local
        );
        let enter = r.handle(CaptureEvent::Move(Point { x: -6, y: 20 }));
        assert!(enter.suppress_local);
        assert!(matches!(&enter.actions[0], RouteAction::Entered(_)));
        assert!(matches!(
            &enter.actions[1],
            RouteAction::Send {
                kind: InputKind::Absolute(_),
                ..
            }
        ));
        r.handle(key(KeyCode::AltRight, State::Down));
        let leave = r.handle(CaptureEvent::Move(Point { x: 0, y: 20 }));
        assert!(!leave.suppress_local);
        assert!(matches!(&leave.actions[0], RouteAction::ReleaseAll(_)));
        assert!(r.handle(key(KeyCode::AltRight, State::Up)).suppress_local);
    }

    #[test]
    fn adjacent_remote_displays_handoff_with_a_shorter_guard() {
        let target = |id: &str| RemoteTarget {
            device_id: id.into(),
            display_id: "screen".into(),
            size: Size {
                width: 100,
                height: 100,
            },
        };
        let layout = MonitorLayout::new(
            vec![
                test_display("local", 0, 0, 100, 100),
                test_display("first", 100, 0, 100, 100),
                test_display("second", 200, 0, 100, 100),
            ],
            vec![
                Assignment {
                    local_display_id: "first".into(),
                    target: target("first"),
                },
                Assignment {
                    local_display_id: "second".into(),
                    target: target("second"),
                },
            ],
        )
        .unwrap();
        let mut router =
            Router::new(layout, RoutingConfig::default(), Point { x: 50, y: 50 }).unwrap();
        router.handle(CaptureEvent::Move(Point { x: 110, y: 50 }));
        router.handle(key(KeyCode::ShiftLeft, State::Down));
        router.handle(CaptureEvent::Move(Point { x: 200, y: 50 }));
        assert_eq!(router.active_target().unwrap().device_id, "first");
        let handoff = router.handle(CaptureEvent::Move(Point { x: 201, y: 50 }));
        assert_eq!(router.active_target().unwrap().device_id, "second");
        assert!(
            matches!(&handoff.actions[0], RouteAction::ReleaseAll(t) if t.device_id == "first")
        );
        assert!(handoff.actions.iter().any(|action| matches!(
            action,
            RouteAction::Send { target, kind: InputKind::Key { key: KeyCode::ShiftLeft, state: State::Down } }
                if target.device_id == "second"
        )));
    }
    #[test]
    fn local_key_up_is_allowed_after_entry() {
        let mut r = router();
        r.handle(key(KeyCode::ControlLeft, State::Down));
        let enter = r.handle(CaptureEvent::Move(Point { x: -10, y: 20 }));
        assert!(enter.actions.iter().any(|a| matches!(
            a,
            RouteAction::Send {
                kind: InputKind::Key {
                    key: KeyCode::ControlLeft,
                    state: State::Down
                },
                ..
            }
        )));
        let up = r.handle(key(KeyCode::ControlLeft, State::Up));
        assert!(!up.suppress_local);
        assert!(up.actions.iter().any(|a| matches!(
            a,
            RouteAction::Send {
                kind: InputKind::Key {
                    key: KeyCode::ControlLeft,
                    state: State::Up
                },
                ..
            }
        )));
    }
    #[test]
    fn emergency_and_disconnect_release() {
        let mut r = router();
        r.handle(CaptureEvent::Move(Point { x: -10, y: 20 }));
        for k in [KeyCode::ControlLeft, KeyCode::AltLeft, KeyCode::ShiftLeft] {
            r.handle(key(k, State::Down));
        }
        let out = r.handle(key(KeyCode::F12, State::Down));
        assert!(!out.suppress_local);
        assert!(matches!(out.actions[0], RouteAction::ReleaseAll(_)));
        assert!(matches!(out.actions[1], RouteAction::Emergency));
        assert!(!r.is_armed());
        let mut r = router();
        r.handle(CaptureEvent::Move(Point { x: -10, y: 20 }));
        assert!(matches!(
            r.disconnect("pc").actions[0],
            RouteAction::ReleaseAll(_)
        ));
        assert!(
            !r.handle(CaptureEvent::Move(Point { x: -20, y: 20 }))
                .suppress_local
        );
    }

    #[test]
    fn switching_releases_old_target_and_does_not_send_the_chord() {
        let target = |id: &str| RemoteTarget {
            device_id: id.into(),
            display_id: "screen".into(),
            size: Size {
                width: 100,
                height: 100,
            },
        };
        let layout = MonitorLayout::new(
            vec![
                test_display("local", 0, 0, 100, 100),
                test_display("left", -100, 0, 100, 100),
                test_display("right", 100, 0, 100, 100),
            ],
            vec![
                Assignment {
                    local_display_id: "left".into(),
                    target: target("left"),
                },
                Assignment {
                    local_display_id: "right".into(),
                    target: target("right"),
                },
            ],
        )
        .unwrap();
        let mut router =
            Router::new(layout, RoutingConfig::default(), Point { x: 50, y: 50 }).unwrap();
        router.set_switch_shortcuts(
            SwitchShortcut {
                key: KeyCode::F9,
                shift: false,
            },
            SwitchShortcut {
                key: KeyCode::F10,
                shift: false,
            },
        );
        router.handle(key(KeyCode::ControlLeft, State::Down));
        router.handle(key(KeyCode::AltLeft, State::Down));
        let first = router.handle(key(KeyCode::F9, State::Down));
        assert!(first.suppress_local);
        assert_eq!(router.active_target().unwrap().device_id, "left");
        assert!(!first.actions.iter().any(|a| matches!(
            a,
            RouteAction::Send {
                kind: InputKind::Key { .. },
                ..
            }
        )));
        assert!(
            router
                .handle(key(KeyCode::F9, State::Down))
                .actions
                .is_empty()
        );
        router.handle(key(KeyCode::F9, State::Up));
        let second = router.handle(key(KeyCode::F9, State::Down));
        assert!(matches!(&second.actions[0], RouteAction::ReleaseAll(t) if t.device_id == "left"));
        assert_eq!(router.active_target().unwrap().device_id, "right");
        router.handle(key(KeyCode::F9, State::Up));
        router.handle(key(KeyCode::F10, State::Down));
        assert_eq!(router.active_target().unwrap().device_id, "left");
    }
    #[test]
    fn injected_events_never_route() {
        let mut r = router();
        r.handle(CaptureEvent::Move(Point { x: -10, y: 20 }));
        let out = r.handle(CaptureEvent::Injected);
        assert!(!out.suppress_local && out.actions.is_empty());
    }
}
