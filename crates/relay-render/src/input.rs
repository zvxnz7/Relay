use crate::{Result, Viewport};
use relay_input::{
    Assignment, CaptureEvent, InputKind, MonitorLayout, Point, Rect, RemoteTarget, RouteAction,
    Router, Routing, RoutingConfig, denormalize,
};
use relay_media::Display;

/// Convert monitor-relative input actions into the displayed video coordinates.
/// Letterbox movements are discarded. The host must deliver ReleaseAll reliably.
pub fn map_routing(
    mut routing: Routing,
    monitor: Rect,
    client: Rect,
    viewport: Viewport,
) -> Result<Routing> {
    let mut mapped = small_actions();
    for action in routing.actions {
        match action {
            RouteAction::Send {
                target,
                kind: InputKind::Absolute(p),
            } => {
                let physical = denormalize(monitor, p)?;
                let local = Point {
                    x: physical.x.saturating_sub(client.x),
                    y: physical.y.saturating_sub(client.y),
                };
                if let Some(position) = viewport.map(local)? {
                    mapped.push(RouteAction::Send {
                        target,
                        kind: InputKind::Absolute(position),
                    });
                } else {
                    routing.suppress_local = false;
                }
            }
            action => mapped.push(action),
        }
    }
    routing.actions = mapped;
    Ok(routing)
}

fn small_actions() -> smallvec::SmallVec<[RouteAction; 3]> {
    smallvec::SmallVec::new()
}

/// Assign a physical monitor to a remote view. No native hooks are opened by
/// this object. A host may pass its Router to relay-input's opt-in capture.
pub struct ViewInputRouter {
    router: Router,
    monitor: Rect,
    display_id: String,
}

impl ViewInputRouter {
    pub fn new(
        displays: Vec<Display>,
        destination_id: &str,
        target: RemoteTarget,
        initial: Point,
    ) -> Result<Self> {
        let monitor = displays
            .iter()
            .find(|d| d.id.0 == destination_id)
            .ok_or_else(|| {
                crate::RenderError::Invalid("destination monitor is disconnected".into())
            })?
            .bounds;
        let layout = MonitorLayout::new(
            displays,
            vec![Assignment {
                local_display_id: destination_id.into(),
                target,
            }],
        )?;
        Ok(Self {
            router: Router::new(layout, RoutingConfig::default(), initial)?,
            monitor,
            display_id: destination_id.into(),
        })
    }

    /// Limit activation to the visible video area on the assigned monitor.
    /// Call before starting native capture. Rebuild the router after a window
    /// move, resize, DPI change or video geometry change.
    pub fn set_viewport(&mut self, client: Rect, viewport: Viewport) -> Result<()> {
        if client.width != viewport.client.width || client.height != viewport.client.height {
            return Err(crate::RenderError::Invalid(
                "viewport and client sizes differ".into(),
            ));
        }
        let d = viewport.destination;
        if d.x < 0
            || d.y < 0
            || d.width == 0
            || d.height == 0
            || i64::from(d.x) + i64::from(d.width) > i64::from(client.width)
            || i64::from(d.y) + i64::from(d.height) > i64::from(client.height)
        {
            return Err(crate::RenderError::Invalid(
                "invalid viewport destination".into(),
            ));
        }
        let left = (i64::from(client.x) + i64::from(d.x)).max(i64::from(self.monitor.x));
        let top = (i64::from(client.y) + i64::from(d.y)).max(i64::from(self.monitor.y));
        let right = (i64::from(client.x) + i64::from(d.x) + i64::from(d.width))
            .min(i64::from(self.monitor.x) + i64::from(self.monitor.width));
        let bottom = (i64::from(client.y) + i64::from(d.y) + i64::from(d.height))
            .min(i64::from(self.monitor.y) + i64::from(self.monitor.height));
        if left >= right || top >= bottom || left > i64::from(i32::MAX) || top > i64::from(i32::MAX)
        {
            return Err(crate::RenderError::Invalid(
                "video does not intersect the assigned monitor".into(),
            ));
        }
        self.router.restrict_to_region(
            &self.display_id,
            Rect {
                x: left as i32,
                y: top as i32,
                width: (right - left) as u32,
                height: (bottom - top) as u32,
            },
        )?;
        Ok(())
    }

    pub fn handle(
        &mut self,
        event: CaptureEvent,
        client: Rect,
        viewport: Viewport,
    ) -> Result<Routing> {
        map_routing(self.router.handle(event), self.monitor, client, viewport)
    }

    pub fn stop(&mut self) -> Routing {
        self.router.stop()
    }

    /// Transfer the state machine to native capture. Start it in Observe mode
    /// for demonstrations and apply map_routing to its notices.
    pub fn into_native(self) -> Router {
        self.router
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScaleMode;
    use relay_input::{KeyCode, Size, State};
    use relay_media::DisplayId;
    fn display(id: &str, x: i32, width: u32, height: u32) -> Display {
        Display {
            id: DisplayId(id.into()),
            name: id.into(),
            size: Size { width, height },
            bounds: Rect {
                x,
                y: 0,
                width,
                height,
            },
            refresh_hz: None,
            adapter: "test".into(),
        }
    }
    #[test]
    fn maps_negative_monitor_and_releases_on_emergency() {
        let displays = vec![
            display("local", 0, 100, 100),
            display("view", -200, 200, 100),
        ];
        let target = RemoteTarget {
            device_id: "simulated".into(),
            display_id: "screen".into(),
            size: Size {
                width: 100,
                height: 100,
            },
        };
        let mut router =
            ViewInputRouter::new(displays, "view", target, Point { x: 1, y: 50 }).unwrap();
        let client = Rect {
            x: -200,
            y: 0,
            width: 200,
            height: 100,
        };
        let view = Viewport::new(
            Size {
                width: 100,
                height: 100,
            },
            Size {
                width: 200,
                height: 100,
            },
            ScaleMode::Fit,
        )
        .unwrap();
        let entered = router
            .handle(CaptureEvent::Move(Point { x: -75, y: 50 }), client, view)
            .unwrap();
        assert!(
            entered
                .actions
                .iter()
                .any(|a| matches!(a, RouteAction::Entered(_)))
        );
        assert!(entered.actions.iter().any(|a| matches!(
            a,
            RouteAction::Send {
                kind: InputKind::Absolute(_),
                ..
            }
        )));
        for key in [
            KeyCode::ControlLeft,
            KeyCode::AltLeft,
            KeyCode::ShiftLeft,
            KeyCode::F12,
        ] {
            let result = router
                .handle(
                    CaptureEvent::Key {
                        key,
                        state: State::Down,
                    },
                    client,
                    view,
                )
                .unwrap();
            if key == KeyCode::F12 {
                assert!(
                    result
                        .actions
                        .iter()
                        .any(|a| matches!(a, RouteAction::ReleaseAll(_)))
                );
                assert!(
                    result
                        .actions
                        .iter()
                        .any(|a| matches!(a, RouteAction::Emergency))
                );
            }
        }
        assert!(router.stop().actions.is_empty());
    }

    #[test]
    fn letterbox_never_activates_or_suppresses_and_exit_releases() {
        let displays = vec![
            display("local", 0, 100, 100),
            display("view", -200, 200, 100),
        ];
        let target = RemoteTarget {
            device_id: "sim".into(),
            display_id: "screen".into(),
            size: Size {
                width: 100,
                height: 100,
            },
        };
        let mut router =
            ViewInputRouter::new(displays, "view", target, Point { x: 20, y: 50 }).unwrap();
        let client = Rect {
            x: -200,
            y: 0,
            width: 200,
            height: 100,
        };
        let viewport = Viewport::new(
            Size {
                width: 100,
                height: 100,
            },
            Size {
                width: 200,
                height: 100,
            },
            ScaleMode::Fit,
        )
        .unwrap();
        router.set_viewport(client, viewport).unwrap();
        let bar = router
            .handle(
                CaptureEvent::Move(Point { x: -190, y: 50 }),
                client,
                viewport,
            )
            .unwrap();
        assert!(!bar.suppress_local && bar.actions.is_empty());
        let enter = router
            .handle(
                CaptureEvent::Move(Point { x: -140, y: 50 }),
                client,
                viewport,
            )
            .unwrap();
        assert!(
            enter.suppress_local
                && enter
                    .actions
                    .iter()
                    .any(|a| matches!(a, RouteAction::Entered(_)))
        );
        let leave = router
            .handle(
                CaptureEvent::Move(Point { x: -190, y: 50 }),
                client,
                viewport,
            )
            .unwrap();
        assert!(
            !leave.suppress_local
                && leave
                    .actions
                    .iter()
                    .any(|a| matches!(a, RouteAction::ReleaseAll(_)))
        );
    }
}
