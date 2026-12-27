use super::{GAMEPAD_BUTTONS, GamepadState, Result, native_error};
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
use windows_sys::Win32::{
    Foundation::ERROR_DEVICE_NOT_CONNECTED,
    UI::Input::XboxController::{XINPUT_STATE, XInputGetState},
};

pub(super) struct Capture {
    slot: Option<u32>,
}

impl Capture {
    pub fn new() -> Self {
        Self { slot: None }
    }

    pub fn poll(&mut self) -> Result<Option<GamepadState>> {
        let previous = self.slot;
        let slots = previous
            .into_iter()
            .chain((0..4).filter(|slot| Some(*slot) != previous));
        for slot in slots {
            let mut state = XINPUT_STATE::default();
            // The structure is writable for the duration of this call.
            let result = unsafe { XInputGetState(slot, &mut state) };
            if result == ERROR_DEVICE_NOT_CONNECTED {
                continue;
            }
            if result != 0 {
                return Err(native_error(format!("XInput error {result}")));
            }
            self.slot = Some(slot);
            let pad = state.Gamepad;
            return Ok(Some(GamepadState {
                buttons: pad.wButtons & GAMEPAD_BUTTONS,
                left_trigger: pad.bLeftTrigger,
                right_trigger: pad.bRightTrigger,
                left_x: pad.sThumbLX,
                left_y: pad.sThumbLY,
                right_x: pad.sThumbRX,
                right_y: pad.sThumbRY,
            }));
        }
        self.slot = None;
        Ok(None)
    }
}

pub(super) fn check_available() -> Result<()> {
    Client::connect()
        .map(|_| ())
        .map_err(|error| native_error(format!("ViGEmBus unavailable: {error:?}")))
}

pub(super) struct Output(Xbox360Wired<Client>);

impl Output {
    pub fn open() -> Result<Self> {
        let client = Client::connect()
            .map_err(|error| native_error(format!("ViGEmBus unavailable: {error:?}")))?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target
            .plugin()
            .map_err(|error| native_error(format!("cannot attach virtual gamepad: {error:?}")))?;
        // Do not wait indefinitely in the driver if the device cannot start.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match target.update(&XGamepad::default()) {
                Ok(()) => return Ok(Self(target)),
                Err(vigem_client::Error::TargetNotReady) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => {
                    return Err(native_error(format!(
                        "virtual gamepad not ready: {error:?}"
                    )));
                }
            }
        }
    }

    pub fn update(&mut self, state: GamepadState) -> Result<()> {
        let report = XGamepad {
            buttons: XButtons::from(state.buttons),
            left_trigger: state.left_trigger,
            right_trigger: state.right_trigger,
            thumb_lx: state.left_x,
            thumb_ly: state.left_y,
            thumb_rx: state.right_x,
            thumb_ry: state.right_y,
        };
        self.0
            .update(&report)
            .map_err(|error| native_error(format!("virtual gamepad update failed: {error:?}")))
    }
}
