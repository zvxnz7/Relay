//! Read-only compatibility checks. No capture, hooks, file or clipboard access.
use crate::{AppError, Result};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeReport {
    displays: usize,
    file_chunk_bytes: usize,
    clipboard_bytes: usize,
}

#[cfg(any(windows, target_os = "linux"))]
fn inspect(displays: Vec<relay_media::Display>) -> Result<NativeReport> {
    use relay_render::{ScaleMode, Viewport};
    if displays.is_empty() {
        return Err(AppError::Unexpected("No native displays found".into()));
    }
    let layout = relay_input::MonitorLayout::new(displays, vec![])
        .map_err(|e| AppError::Unexpected(e.to_string()))?;
    for display in layout.displays() {
        let client = relay_media::Size {
            width: display.bounds.width,
            height: display.bounds.height,
        };
        Viewport::new(display.size, client, ScaleMode::Fit)
            .map_err(|e| AppError::Unexpected(e.to_string()))?;
    }
    Ok(NativeReport {
        displays: layout.displays().len(),
        file_chunk_bytes: relay_files::transfer::MAX_CHUNK,
        clipboard_bytes: relay_clipboard::HARD_LIMIT,
    })
}

#[tauri::command]
pub async fn native_report() -> Result<NativeReport> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let displays =
            relay_media::enumerate_displays().map_err(|e| AppError::Unexpected(e.to_string()))?;
        inspect(displays)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(AppError::Unexpected(
        "Native engines require Windows or Linux".into(),
    ))
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use relay_media::{Display, DisplayId, Rect, Size};

    fn display(x: i32) -> Display {
        Display {
            id: DisplayId(x.to_string()),
            name: String::new(),
            adapter: String::new(),
            refresh_hz: None,
            size: Size::new(1920, 1080).unwrap(),
            bounds: Rect {
                x,
                y: 0,
                width: 1920,
                height: 1080,
            },
        }
    }

    #[test]
    fn checks_layout_and_exposes_native_limits() {
        let report = inspect(vec![display(-1920), display(0)]).unwrap();
        let data = serde_json::to_value(report).unwrap();
        assert_eq!(data["displays"], 2);
        assert_eq!(data["fileChunkBytes"], relay_files::transfer::MAX_CHUNK);
        assert_eq!(data["clipboardBytes"], relay_clipboard::HARD_LIMIT);
    }

    #[test]
    #[ignore = "requires an interactive desktop with independent displays"]
    fn check_attached_displays() {
        let report = tauri::async_runtime::block_on(native_report()).unwrap();
        println!("{report:?}");
        assert!(report.displays > 0);
    }

    #[test]
    fn rejects_missing_or_overlapping_displays() {
        assert!(inspect(vec![]).is_err());
        assert!(inspect(vec![display(0), display(1)]).is_err());
    }
}
/// List local system audio outputs without opening a capture stream.
#[tauri::command]
pub async fn audio_outputs() -> crate::Result<Vec<String>> {
    relay_agent::desktop::audio_outputs()
        .await
        .map_err(|e| crate::AppError::Controller(e.to_string()))
}

/// List local input devices without opening a microphone.
#[tauri::command]
pub async fn audio_inputs() -> crate::Result<Vec<String>> {
    relay_agent::desktop::audio_inputs()
        .await
        .map_err(|e| crate::AppError::Controller(e.to_string()))
}
