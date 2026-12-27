//! Stable local keys for saved monitor assignments. Capture IDs can contain
//! runtime adapter or X server IDs that change after a restart.
use crate::{Display, MediaError, Result};

/// Return a locally stored key for a display. Resolve it against a fresh
/// enumeration before starting capture. An unavailable identity is an error.
pub fn display_persistence_key(display: &Display) -> Result<String> {
    #[cfg(windows)]
    return windows_key(&display.name);
    #[cfg(target_os = "linux")]
    {
        if !display.id.0.starts_with("x11:") {
            return Err(MediaError::Unsupported("display cannot be saved".into()));
        }
        output_key("x11-output:", &display.name)
    }
}

fn output_key(prefix: &str, name: &str) -> Result<String> {
    if name.is_empty() || name.len() > 400 || name.chars().any(char::is_control) {
        return Err(MediaError::InvalidConfig("invalid display identity".into()));
    }
    Ok(format!("{prefix}{name}"))
}

#[cfg(windows)]
fn windows_key(source: &str) -> Result<String> {
    use std::mem::size_of;
    use windows::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };
    use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
    use windows::core::PCWSTR;

    let source: Vec<u16> = source.encode_utf16().chain(Some(0)).collect();
    let mut monitors = Vec::new();
    for index in 0..=32 {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let found = unsafe {
            EnumDisplayDevicesW(
                PCWSTR(source.as_ptr()),
                index,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        };
        if !found.as_bool() {
            break;
        }
        if index == 32 {
            return Err(MediaError::InvalidConfig(
                "too many monitor identities".into(),
            ));
        }
        if device.StateFlags.0 & DISPLAY_DEVICE_ACTIVE.0 == 0 {
            continue;
        }
        let end = device
            .DeviceID
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(device.DeviceID.len());
        let id = String::from_utf16(&device.DeviceID[..end])
            .map_err(|_| MediaError::InvalidConfig("invalid monitor identity".into()))?;
        if !id.is_empty() && !id.chars().any(char::is_control) && !id.contains('|') {
            monitors.push(id.to_ascii_lowercase());
        }
    }
    monitors.sort();
    monitors.dedup();
    if monitors.is_empty() {
        return Err(MediaError::Unsupported(
            "Windows did not provide a monitor identity for this display".into(),
        ));
    }
    output_key("win-monitor:", &monitors.join("|"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_reject_empty_and_control_characters() {
        assert_eq!(
            output_key("x11-output:", "HDMI-1").unwrap(),
            "x11-output:HDMI-1"
        );
        assert!(output_key("x11-output:", "").is_err());
        assert!(output_key("x11-output:", "HDMI\n1").is_err());
        assert!(output_key("win-monitor:", &"x".repeat(401)).is_err());
    }
}
