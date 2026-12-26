use crate::{InputError, Result};
use serde::{Deserialize, Serialize};

/// USB HID keyboard usage IDs, independent of the active keyboard layout.
/// The remaining fields map to Set 1 make codes, E0 prefixes and Linux evdev codes.
macro_rules! keys {
    ($($name:ident = $hid:literal, $scan:literal, $extended:literal, $evdev:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "u16", into = "u16")]
        #[repr(u16)]
        pub enum KeyCode { $($name = $hid,)+ }
        impl From<KeyCode> for u16 {
            fn from(key: KeyCode) -> Self { key as u16 }
        }
        impl TryFrom<u16> for KeyCode {
            type Error = &'static str;
            fn try_from(usage: u16) -> std::result::Result<Self, Self::Error> {
                Self::from_usage(usage).ok_or("unknown USB HID keyboard usage")
            }
        }
        impl KeyCode {
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];
            pub fn from_usage(usage: u16) -> Option<Self> {
                match usage { $($hid => Some(Self::$name),)+ _ => None }
            }
            pub(crate) fn codes(self) -> (u16, bool, u16) {
                match self { $(Self::$name => ($scan, $extended, $evdev),)+ }
            }
            #[cfg(windows)]
            pub(crate) fn from_scan(scan: u16, extended: bool) -> Option<Self> {
                Self::ALL.iter().copied().find(|k| {
                    let (s, e, _) = k.codes(); s == scan && e == extended && *k != Self::Pause
                })
            }
            #[cfg(target_os = "linux")]
            pub(crate) fn from_evdev(code: u16) -> Option<Self> {
                Self::ALL.iter().copied().find(|k| k.codes().2 == code)
            }
        }
    };
}
keys! {
    A=0x04,0x1e,false,30; B=0x05,0x30,false,48; C=0x06,0x2e,false,46;
    D=0x07,0x20,false,32; E=0x08,0x12,false,18; F=0x09,0x21,false,33;
    G=0x0a,0x22,false,34; H=0x0b,0x23,false,35; I=0x0c,0x17,false,23;
    J=0x0d,0x24,false,36; K=0x0e,0x25,false,37; L=0x0f,0x26,false,38;
    M=0x10,0x32,false,50; N=0x11,0x31,false,49; O=0x12,0x18,false,24;
    P=0x13,0x19,false,25; Q=0x14,0x10,false,16; R=0x15,0x13,false,19;
    S=0x16,0x1f,false,31; T=0x17,0x14,false,20; U=0x18,0x16,false,22;
    V=0x19,0x2f,false,47; W=0x1a,0x11,false,17; X=0x1b,0x2d,false,45;
    Y=0x1c,0x15,false,21; Z=0x1d,0x2c,false,44;
    Digit1=0x1e,0x02,false,2; Digit2=0x1f,0x03,false,3; Digit3=0x20,0x04,false,4;
    Digit4=0x21,0x05,false,5; Digit5=0x22,0x06,false,6; Digit6=0x23,0x07,false,7;
    Digit7=0x24,0x08,false,8; Digit8=0x25,0x09,false,9; Digit9=0x26,0x0a,false,10;
    Digit0=0x27,0x0b,false,11; Enter=0x28,0x1c,false,28; Escape=0x29,0x01,false,1;
    Backspace=0x2a,0x0e,false,14; Tab=0x2b,0x0f,false,15; Space=0x2c,0x39,false,57;
    Minus=0x2d,0x0c,false,12; Equal=0x2e,0x0d,false,13;
    BracketLeft=0x2f,0x1a,false,26; BracketRight=0x30,0x1b,false,27;
    Backslash=0x31,0x2b,false,43; Semicolon=0x33,0x27,false,39;
    Quote=0x34,0x28,false,40; Backquote=0x35,0x29,false,41;
    Comma=0x36,0x33,false,51; Period=0x37,0x34,false,52; Slash=0x38,0x35,false,53;
    CapsLock=0x39,0x3a,false,58;
    F1=0x3a,0x3b,false,59; F2=0x3b,0x3c,false,60; F3=0x3c,0x3d,false,61;
    F4=0x3d,0x3e,false,62; F5=0x3e,0x3f,false,63; F6=0x3f,0x40,false,64;
    F7=0x40,0x41,false,65; F8=0x41,0x42,false,66; F9=0x42,0x43,false,67;
    F10=0x43,0x44,false,68; F11=0x44,0x57,false,87; F12=0x45,0x58,false,88;
    PrintScreen=0x46,0x37,true,99; ScrollLock=0x47,0x46,false,70;
    Pause=0x48,0x45,false,119; Insert=0x49,0x52,true,110; Home=0x4a,0x47,true,102;
    PageUp=0x4b,0x49,true,104; Delete=0x4c,0x53,true,111; End=0x4d,0x4f,true,107;
    PageDown=0x4e,0x51,true,109; ArrowRight=0x4f,0x4d,true,106;
    ArrowLeft=0x50,0x4b,true,105; ArrowDown=0x51,0x50,true,108; ArrowUp=0x52,0x48,true,103;
    NumLock=0x53,0x45,true,69; NumpadDivide=0x54,0x35,true,98;
    NumpadMultiply=0x55,0x37,false,55; NumpadSubtract=0x56,0x4a,false,74;
    NumpadAdd=0x57,0x4e,false,78; NumpadEnter=0x58,0x1c,true,96;
    Numpad1=0x59,0x4f,false,79; Numpad2=0x5a,0x50,false,80; Numpad3=0x5b,0x51,false,81;
    Numpad4=0x5c,0x4b,false,75; Numpad5=0x5d,0x4c,false,76; Numpad6=0x5e,0x4d,false,77;
    Numpad7=0x5f,0x47,false,71; Numpad8=0x60,0x48,false,72; Numpad9=0x61,0x49,false,73;
    Numpad0=0x62,0x52,false,82; NumpadDecimal=0x63,0x53,false,83;
    IntlBackslash=0x64,0x56,false,86; ContextMenu=0x65,0x5d,true,127;
    F13=0x68,0x64,false,183; F14=0x69,0x65,false,184; F15=0x6a,0x66,false,185;
    F16=0x6b,0x67,false,186; F17=0x6c,0x68,false,187; F18=0x6d,0x69,false,188;
    F19=0x6e,0x6a,false,189; F20=0x6f,0x6b,false,190; F21=0x70,0x6c,false,191;
    F22=0x71,0x6d,false,192; F23=0x72,0x6e,false,193; F24=0x73,0x76,false,194;
    ControlLeft=0xe0,0x1d,false,29; ShiftLeft=0xe1,0x2a,false,42;
    AltLeft=0xe2,0x38,false,56; MetaLeft=0xe3,0x5b,true,125;
    ControlRight=0xe4,0x1d,true,97; ShiftRight=0xe5,0x36,false,54;
    AltRight=0xe6,0x38,true,100; MetaRight=0xe7,0x5c,true,126;
}

impl KeyCode {
    pub fn is_modifier(self) -> bool {
        (self as u16) >= 0xe0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    /// Right Alt is distinct from left Alt and is used for AltGr on Polish layouts.
    pub alt_gr: bool,
}

impl Modifiers {
    pub fn from_keys(mut held: impl FnMut(KeyCode) -> bool) -> Self {
        Self {
            control: held(KeyCode::ControlLeft) || held(KeyCode::ControlRight),
            alt: held(KeyCode::AltLeft) || held(KeyCode::AltRight),
            shift: held(KeyCode::ShiftLeft) || held(KeyCode::ShiftRight),
            meta: held(KeyCode::MetaLeft) || held(KeyCode::MetaRight),
            alt_gr: held(KeyCode::AltRight),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl Button {
    pub const ALL: [Self; 5] = [
        Self::Left,
        Self::Right,
        Self::Middle,
        Self::Back,
        Self::Forward,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Down,
    Up,
}

/// Physical desktop pixels, including negative monitor origins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Inclusive 0..=65535 coordinates within one remote display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    Key {
        key: KeyCode,
        state: State,
    },
    /// An additional press for a non-modifier key already held by the session.
    KeyRepeat(KeyCode),
    Button {
        button: Button,
        state: State,
    },
    Absolute(NormalizedPoint),
    Relative {
        dx: i32,
        dy: i32,
    },
    /// Windows-compatible wheel units, 120 per detent. Positive vertical is up.
    Scroll {
        vertical: i32,
        horizontal: i32,
    },
}

impl InputKind {
    pub fn is_motion(self) -> bool {
        matches!(self, Self::Absolute(_) | Self::Relative { .. })
    }
    pub fn validate(self) -> Result<()> {
        match self {
            Self::Relative { dx, dy } if dx.unsigned_abs() > 32767 || dy.unsigned_abs() > 32767 => {
                Err(InputError::Invalid(
                    "relative movement exceeds 32767".into(),
                ))
            }
            Self::Scroll {
                vertical,
                horizontal,
            } if vertical.unsigned_abs() > 12000 || horizontal.unsigned_abs() > 12000 => {
                Err(InputError::Invalid("scroll exceeds 100 detents".into()))
            }
            _ => Ok(()),
        }
    }
}

/// The host binds this event to an authenticated session. Timestamps are monotonic
/// microseconds in that session. Sequence numbers must increase, with gaps allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEvent {
    pub sequence: u64,
    pub timestamp_us: u64,
    pub kind: InputKind,
}
