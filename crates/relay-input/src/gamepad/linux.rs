use super::{GamepadState, Result, native_error};
use evdev::{
    AbsInfo, AbsoluteAxisCode as Axis, AttributeSet, BusType, Device, EventType, InputEvent,
    InputId, KeyCode as Key, UinputAbsSetup, uinput::VirtualDevice,
};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    time::{Duration, Instant},
};

const NAME: &str = "Relay virtual gamepad";
const BUTTONS: [(Key, u16); 14] = [
    (Key::BTN_DPAD_UP, 0x0001),
    (Key::BTN_DPAD_DOWN, 0x0002),
    (Key::BTN_DPAD_LEFT, 0x0004),
    (Key::BTN_DPAD_RIGHT, 0x0008),
    (Key::BTN_START, 0x0010),
    (Key::BTN_SELECT, 0x0020),
    (Key::BTN_THUMBL, 0x0040),
    (Key::BTN_THUMBR, 0x0080),
    (Key::BTN_TL, 0x0100),
    (Key::BTN_TR, 0x0200),
    (Key::BTN_SOUTH, 0x1000),
    (Key::BTN_EAST, 0x2000),
    (Key::BTN_WEST, 0x4000),
    (Key::BTN_NORTH, 0x8000),
];
const AXES: [Axis; 6] = [
    Axis::ABS_X,
    Axis::ABS_Y,
    Axis::ABS_RX,
    Axis::ABS_RY,
    Axis::ABS_Z,
    Axis::ABS_RZ,
];

fn axis_value(value: i32, min: i32, max: i32, invert: bool) -> i16 {
    if max <= min {
        return 0;
    }
    let value = i64::from(value.clamp(min, max)) - i64::from(min);
    let scaled = value * 65535 / (i64::from(max) - i64::from(min)) - 32768;
    (if invert { -scaled } else { scaled }).clamp(-32768, 32767) as i16
}

fn trigger_value(value: i32, min: i32, max: i32) -> u8 {
    if max <= min {
        return 0;
    }
    let value = i64::from(value.clamp(min, max)) - i64::from(min);
    (value * 255 / (i64::from(max) - i64::from(min))) as u8
}

fn hat_buttons(x: i32, y: i32) -> u16 {
    (if x < 0 {
        4
    } else if x > 0 {
        8
    } else {
        0
    }) | (if y < 0 {
        1
    } else if y > 0 {
        2
    } else {
        0
    })
}

struct Pad {
    device: Device,
    ranges: BTreeMap<u16, (i32, i32)>,
    state: GamepadState,
    buttons: u16,
    hat_x: i32,
    hat_y: i32,
}

impl Pad {
    fn open(device: Device) -> Result<Self> {
        device.set_nonblocking(true).map_err(native_error)?;
        let keys = device.get_key_state().map_err(native_error)?;
        let mut buttons = 0;
        for (key, bit) in BUTTONS {
            if keys.contains(key) {
                buttons |= bit;
            }
        }
        let axes: Vec<_> = device.get_absinfo().map_err(native_error)?.collect();
        let ranges = axes
            .iter()
            .map(|(axis, info)| (axis.0, (info.minimum(), info.maximum())))
            .collect();
        let mut pad = Self {
            device,
            ranges,
            state: GamepadState::default(),
            buttons,
            hat_x: 0,
            hat_y: 0,
        };
        for (axis, info) in axes {
            pad.axis(axis, info.value());
        }
        pad.state.buttons = pad.buttons | hat_buttons(pad.hat_x, pad.hat_y);
        Ok(pad)
    }

    fn axis(&mut self, axis: Axis, value: i32) {
        let (min, max) = self.ranges.get(&axis.0).copied().unwrap_or((0, 0));
        match axis {
            Axis::ABS_X => self.state.left_x = axis_value(value, min, max, false),
            Axis::ABS_Y => self.state.left_y = axis_value(value, min, max, true),
            Axis::ABS_RX => self.state.right_x = axis_value(value, min, max, false),
            Axis::ABS_RY => self.state.right_y = axis_value(value, min, max, true),
            Axis::ABS_Z => self.state.left_trigger = trigger_value(value, min, max),
            Axis::ABS_RZ => self.state.right_trigger = trigger_value(value, min, max),
            Axis::ABS_HAT0X => self.hat_x = value,
            Axis::ABS_HAT0Y => self.hat_y = value,
            _ => {}
        }
    }

    fn poll(&mut self) -> std::io::Result<()> {
        let events: Vec<_> = match self.device.fetch_events() {
            Ok(events) => events.collect(),
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error),
        };
        for event in events {
            if event.event_type() == EventType::KEY {
                if let Some((_, bit)) = BUTTONS.iter().find(|(key, _)| key.0 == event.code()) {
                    if event.value() == 0 {
                        self.buttons &= !bit;
                    } else {
                        self.buttons |= bit;
                    }
                }
            } else if event.event_type() == EventType::ABSOLUTE {
                self.axis(Axis(event.code()), event.value());
            }
        }
        self.state.buttons = self.buttons | hat_buttons(self.hat_x, self.hat_y);
        Ok(())
    }
}

pub(super) struct Capture {
    pad: Option<Pad>,
    next_scan: Instant,
}

impl Capture {
    pub fn new() -> Self {
        Self {
            pad: None,
            next_scan: Instant::now(),
        }
    }

    pub fn poll(&mut self) -> Result<Option<GamepadState>> {
        if self.pad.is_none() && Instant::now() >= self.next_scan {
            self.next_scan = Instant::now() + Duration::from_secs(1);
            let mut candidates: Vec<_> = evdev::enumerate()
                .filter(|(_, device)| {
                    device.name() != Some(NAME)
                        && device.supported_keys().is_some_and(|keys| {
                            keys.contains(Key::BTN_SOUTH) && keys.contains(Key::BTN_EAST)
                        })
                        && device
                            .supported_absolute_axes()
                            .is_some_and(|axes| AXES.iter().all(|axis| axes.contains(*axis)))
                })
                .collect();
            candidates.sort_by(|a, b| a.0.cmp(&b.0));
            if let Some((_, device)) = candidates.into_iter().next() {
                self.pad = Some(Pad::open(device)?);
            }
        }
        if let Some(pad) = &mut self.pad {
            if let Err(error) = pad.poll() {
                if matches!(error.raw_os_error(), Some(libc::ENODEV | libc::EIO))
                    || error.kind() == ErrorKind::NotFound
                {
                    self.pad = None;
                    return Ok(None);
                }
                return Err(native_error(error));
            }
            return Ok(Some(pad.state));
        }
        Ok(None)
    }
}

pub(super) fn check_available() -> Result<()> {
    // The builder opens /dev/uinput without creating a device.
    VirtualDevice::builder().map(|_| ()).map_err(native_error)
}

pub(super) struct Output {
    device: VirtualDevice,
    last: Option<GamepadState>,
}

impl Output {
    pub fn open() -> Result<Self> {
        let keys: AttributeSet<Key> = BUTTONS
            .iter()
            .filter(|(_, bit)| *bit >= 0x10)
            .map(|(key, _)| *key)
            .collect();
        let mut builder = VirtualDevice::builder()
            .map_err(native_error)?
            .name(NAME)
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x045e, 0x028e, 1))
            .with_keys(&keys)
            .map_err(native_error)?;
        for (axis, min, max) in [
            (Axis::ABS_X, -32768, 32767),
            (Axis::ABS_Y, -32768, 32767),
            (Axis::ABS_RX, -32768, 32767),
            (Axis::ABS_RY, -32768, 32767),
            (Axis::ABS_Z, 0, 255),
            (Axis::ABS_RZ, 0, 255),
            (Axis::ABS_HAT0X, -1, 1),
            (Axis::ABS_HAT0Y, -1, 1),
        ] {
            builder = builder
                .with_absolute_axis(&UinputAbsSetup::new(
                    axis,
                    AbsInfo::new(0, min, max, 0, 0, 0),
                ))
                .map_err(native_error)?;
        }
        let device = builder.build().map_err(native_error)?;
        Ok(Self { device, last: None })
    }

    pub fn update(&mut self, state: GamepadState) -> Result<()> {
        if self.last == Some(state) {
            return Ok(());
        }
        let mut events = Vec::with_capacity(22);
        for (key, bit) in BUTTONS {
            if bit >= 0x10 {
                events.push(InputEvent::new(
                    EventType::KEY.0,
                    key.0,
                    i32::from(state.buttons & bit != 0),
                ));
            }
        }
        let x = i32::from(state.buttons & 8 != 0) - i32::from(state.buttons & 4 != 0);
        let y = i32::from(state.buttons & 2 != 0) - i32::from(state.buttons & 1 != 0);
        for (axis, value) in [
            (Axis::ABS_X, i32::from(state.left_x)),
            (Axis::ABS_Y, (-i32::from(state.left_y)).clamp(-32768, 32767)),
            (Axis::ABS_RX, i32::from(state.right_x)),
            (
                Axis::ABS_RY,
                (-i32::from(state.right_y)).clamp(-32768, 32767),
            ),
            (Axis::ABS_Z, i32::from(state.left_trigger)),
            (Axis::ABS_RZ, i32::from(state.right_trigger)),
            (Axis::ABS_HAT0X, x),
            (Axis::ABS_HAT0Y, y),
        ] {
            events.push(InputEvent::new(EventType::ABSOLUTE.0, axis.0, value));
        }
        self.device.emit(&events).map_err(native_error)?;
        self.last = Some(state);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_axes_and_hats() {
        assert_eq!(axis_value(-32768, -32768, 32767, false), -32768);
        assert_eq!(axis_value(32767, -32768, 32767, true), -32767);
        assert_eq!(axis_value(0, 0, 0, false), 0);
        assert_eq!(trigger_value(255, 0, 255), 255);
        assert_eq!(trigger_value(0, -32768, 32767), 127);
        assert_eq!(hat_buttons(-1, 1), 6);
        assert_eq!(hat_buttons(0, 0), 0);
    }
}
