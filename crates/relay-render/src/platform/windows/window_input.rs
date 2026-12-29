use super::*;
use relay_input::{Button, InputKind, KeyCode, Modifiers, Point, State};
use std::collections::BTreeSet;

/// Only consumes messages addressed to the foreground viewer. Never installs
/// global hooks or suppresses input to other applications.
#[derive(Default)]
pub struct WindowInput {
    keys: BTreeSet<KeyCode>,
    buttons: BTreeSet<Button>,
    events: Vec<Option<InputKind>>,
}

impl WindowInput {
    pub fn drain(&mut self) -> impl Iterator<Item = Option<InputKind>> + '_ {
        self.events.drain(..)
    }
    fn release(&mut self) {
        if !self.keys.is_empty() || !self.buttons.is_empty() {
            self.keys.clear();
            self.buttons.clear();
            self.events.push(None);
        }
    }
    fn emit(&mut self, event: InputKind) {
        if event.is_motion()
            && self
                .events
                .last()
                .is_some_and(|x| x.is_some_and(InputKind::is_motion))
        {
            self.events.pop();
        }
        self.events.push(Some(event));
    }
    fn key(&mut self, key: KeyCode, down: bool, repeat: bool) -> bool {
        let mods = Modifiers::from_keys(|k| self.keys.contains(&k));
        if down && key == KeyCode::F12 && mods.control && mods.shift && mods.alt {
            self.release();
            return false;
        }
        if down {
            if self.keys.contains(&key) {
                if !key.is_modifier() {
                    self.emit(InputKind::KeyRepeat(key));
                }
            } else if !repeat {
                self.keys.insert(key);
                self.emit(InputKind::Key {
                    key,
                    state: State::Down,
                });
            }
        } else if self.keys.remove(&key) {
            self.emit(InputKind::Key {
                key,
                state: State::Up,
            });
        }
        true
    }
    fn mouse(&mut self, msg: u32, point: Point, wheel: i32, view: Viewport) -> Result<()> {
        let Some(pos) = view.map(point)? else {
            if !self.buttons.is_empty() {
                self.release();
            }
            return Ok(());
        };
        self.emit(InputKind::Absolute(pos));
        let (button, down) = match msg {
            WM_LBUTTONDOWN => (Button::Left, true),
            WM_LBUTTONUP => (Button::Left, false),
            WM_RBUTTONDOWN => (Button::Right, true),
            WM_RBUTTONUP => (Button::Right, false),
            WM_MBUTTONDOWN => (Button::Middle, true),
            WM_MBUTTONUP => (Button::Middle, false),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                if wheel != 0 && wheel.unsigned_abs() <= 12000 {
                    self.emit(InputKind::Scroll {
                        vertical: if msg == WM_MOUSEWHEEL { wheel } else { 0 },
                        horizontal: if msg == WM_MOUSEHWHEEL { wheel } else { 0 },
                    });
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if if down {
            self.buttons.insert(button)
        } else {
            self.buttons.remove(&button)
        } {
            self.emit(InputKind::Button {
                button,
                state: if down { State::Down } else { State::Up },
            });
        }
        Ok(())
    }
}

impl NativeRenderer {
    pub fn poll_window(&mut self, input: &mut WindowInput, source: Size) -> Result<bool> {
        let _dpi = DpiScope::new();
        // The owned HWND and its queue live on this render thread.
        unsafe {
            if !self.owned
                || self.config.mode != WindowMode::Windowed
                || !IsWindow(Some(self.hwnd)).as_bool()
            {
                return Ok(false);
            }
            let mut msg = MSG::default();
            while input.events.len() < 120
                && PeekMessageW(&mut msg, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool()
            {
                if GetForegroundWindow() != self.hwnd || IsIconic(self.hwnd).as_bool() {
                    input.release();
                } else if msg.hwnd == self.hwnd {
                    let bits = msg.lParam.0;
                    match msg.message {
                        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                            let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
                            if let Some(key) = KeyCode::from_scan(
                                ((bits >> 16) & 255) as u16,
                                bits & (1 << 24) != 0,
                            ) {
                                if key == KeyCode::F4 && bits & (1 << 29) != 0 {
                                    return Ok(false);
                                }
                                if !input.key(key, down, bits & (1 << 30) != 0) {
                                    return Ok(false);
                                }
                            }
                            continue;
                        }
                        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN
                        | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL
                        | WM_MOUSEHWHEEL => {
                            let b = self.client_bounds()?;
                            if b.width > 0 && b.height > 0 {
                                let v = Viewport::new(
                                    source,
                                    Size {
                                        width: b.width,
                                        height: b.height,
                                    },
                                    self.config.scaling,
                                )?;
                                let mut point = Point {
                                    x: bits as i16 as i32,
                                    y: (bits >> 16) as i16 as i32,
                                };
                                if matches!(msg.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
                                    point.x -= b.x;
                                    point.y -= b.y;
                                }
                                input.mouse(
                                    msg.message,
                                    point,
                                    (msg.wParam.0 >> 16) as i16 as i32,
                                    v,
                                )?;
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
                DispatchMessageW(&msg);
                if !IsWindow(Some(self.hwnd)).as_bool() {
                    return Ok(false);
                }
            }
            if GetForegroundWindow() != self.hwnd || IsIconic(self.hwnd).as_bool() {
                input.release();
            } else if !input.buttons.is_empty() {
                let mut cursor = POINT::default();
                GetCursorPos(&mut cursor).map_err(|e| native("read viewer pointer", e))?;
                let b = self.client_bounds()?;
                if cursor.x < b.x
                    || cursor.y < b.y
                    || cursor.x >= b.x.saturating_add(b.width as i32)
                    || cursor.y >= b.y.saturating_add(b.height as i32)
                {
                    input.release();
                }
            }
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_loss_clears_keys_and_ignores_stale_repeats() {
        let mut input = WindowInput::default();
        input.key(KeyCode::ControlLeft, true, false);
        input.release();
        input.key(KeyCode::ControlLeft, true, true);
        input.key(KeyCode::ControlLeft, false, false);
        assert_eq!(input.events.len(), 2);
        assert_eq!(input.events[1], None);
        for key in [KeyCode::ControlLeft, KeyCode::AltLeft, KeyCode::ShiftLeft] {
            assert!(input.key(key, true, false));
        }
        assert!(!input.key(KeyCode::F12, true, false));
        assert!(input.keys.is_empty());
    }
    #[test]
    fn letterbox_does_not_click_and_drag_exit_releases() {
        let mut input = WindowInput::default();
        let v = Viewport::new(
            Size::new(1920, 1080).unwrap(),
            Size::new(800, 800).unwrap(),
            crate::ScaleMode::Fit,
        )
        .unwrap();
        input
            .mouse(WM_LBUTTONDOWN, Point { x: 1, y: 1 }, 0, v)
            .unwrap();
        assert!(input.events.is_empty());
        input
            .mouse(WM_LBUTTONDOWN, Point { x: 400, y: 400 }, 0, v)
            .unwrap();
        assert!(
            matches!(input.events[0],Some(InputKind::Absolute(p)) if (32500..33000).contains(&p.x))
        );
        input
            .mouse(WM_MOUSEMOVE, Point { x: 1, y: 1 }, 0, v)
            .unwrap();
        assert_eq!(input.events.last(), Some(&None));
    }

    #[test]
    #[ignore = "opens a temporary Windows viewer and requires D3D11"]
    fn native_window_resizes_and_presents_synthetic_frames() {
        let display = relay_media::enumerate_displays().unwrap().remove(0);
        let mut config = RenderConfig::new(display);
        config.window_size = Some(Size::new(480, 270).unwrap());
        config.title = "Relay window validation".into();
        let mut renderer = NativeRenderer::open(config).unwrap();
        let mut input = WindowInput::default();
        let source = Size::new(320, 180).unwrap();
        let frame = RawFrame::new(
            source,
            1,
            relay_media::MediaTime(0),
            vec![90; source.bgra_len().unwrap()],
        )
        .unwrap();
        assert!(renderer.poll_window(&mut input, source).unwrap());
        renderer.present(&frame, None).unwrap();
        let before = renderer.client_bounds().unwrap();
        let exact = Size::new(before.width, before.height).unwrap();
        let native = RawFrame::new(
            exact,
            2,
            relay_media::MediaTime(1),
            vec![120; exact.bgra_len().unwrap()],
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while renderer.try_present(&native).unwrap().is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "no free presentation slot"
            );
            assert!(renderer.poll_window(&mut input, source).unwrap());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Direct submission must leave the scaled-frame upload texture intact.
        assert_eq!(
            renderer
                .presenter
                .as_ref()
                .unwrap()
                .upload
                .as_ref()
                .unwrap()
                .0,
            source
        );
        // Only resize the HWND created by this test. No input is injected.
        unsafe {
            SetWindowPos(
                renderer.hwnd,
                None,
                0,
                0,
                640,
                480,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )
            .unwrap();
        }
        assert!(renderer.poll_window(&mut input, source).unwrap());
        let after = renderer.client_bounds().unwrap();
        assert_ne!((before.width, before.height), (after.width, after.height));
        renderer.present(&frame, None).unwrap();
    }
}
