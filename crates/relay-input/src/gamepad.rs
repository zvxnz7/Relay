//! Opt-in gamepad snapshots and native capture and virtual output.
//! A snapshot is complete, so a dropped update cannot leave a button held.
use crate::{InputError, Result};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
#[path = "gamepad/windows.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "gamepad/linux.rs"]
mod native;

/// XInput-compatible buttons. Reserved bits and the guide button are excluded.
pub const GAMEPAD_BUTTONS: u16 = 0xf3ff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamepadState {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

impl GamepadState {
    pub fn validate(self) -> Result<Self> {
        if self.buttons & !GAMEPAD_BUTTONS != 0 {
            return Err(InputError::Invalid("unknown gamepad buttons".into()));
        }
        Ok(self)
    }
}

/// Polls the first compatible controller without grabbing it.
pub struct GamepadCapture(native::Capture);

impl Default for GamepadCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl GamepadCapture {
    pub fn new() -> Self {
        Self(native::Capture::new())
    }

    /// Returns None when no compatible controller is connected.
    pub fn poll(&mut self) -> Result<Option<GamepadState>> {
        self.0.poll()?.map(GamepadState::validate).transpose()
    }
}

/// Owns a virtual controller for the lifetime of an authorized session.
pub struct GamepadOutput(native::Output);

impl GamepadOutput {
    /// Checks access to the existing native backend without creating a device.
    pub fn check_available() -> Result<()> {
        native::check_available()
    }

    pub fn open() -> Result<Self> {
        Ok(Self(native::Output::open()?))
    }

    pub fn update(&mut self, state: GamepadState) -> Result<()> {
        self.0.update(state.validate()?)
    }
}

impl Drop for GamepadOutput {
    fn drop(&mut self) {
        // Device removal also releases all controls if a neutral update fails.
        let _ = self.0.update(GamepadState::default());
    }
}

fn native_error(error: impl std::fmt::Display) -> InputError {
    InputError::Native(format!("gamepad: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_reserved_buttons_and_accepts_all_axes() {
        assert!(GamepadState::default().validate().is_ok());
        assert!(
            GamepadState {
                buttons: GAMEPAD_BUTTONS,
                left_x: i16::MIN,
                right_y: i16::MAX,
                left_trigger: u8::MAX,
                ..Default::default()
            }
            .validate()
            .is_ok()
        );
        for bit in [0x0400, 0x0800] {
            assert!(
                GamepadState {
                    buttons: bit,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }
}
