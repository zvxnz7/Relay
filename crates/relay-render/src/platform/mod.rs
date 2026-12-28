use crate::ScaleMode;
use relay_media::Display;

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(windows)]
pub use windows::{NativeRenderer, WindowInput};
#[cfg(target_os = "linux")]
pub use x11::NativeRenderer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowMode {
    #[default]
    Windowed,
    Borderless,
}

#[derive(Clone, Debug)]
pub struct RenderConfig {
    pub destination: Display,
    pub mode: WindowMode,
    pub scaling: ScaleMode,
    /// Initial client size for a windowed view. Borderless uses the monitor.
    pub window_size: Option<relay_media::Size>,
    pub title: String,
    pub vsync: bool,
}

impl RenderConfig {
    pub fn new(destination: Display) -> Self {
        Self {
            destination,
            mode: WindowMode::Windowed,
            scaling: ScaleMode::Fit,
            window_size: None,
            title: "Relay remote desktop".into(),
            vsync: true,
        }
    }
}

/// Cursor coordinates are in the capture source's pixel space, which may
/// differ from the encoded video size.
#[derive(Clone, Copy)]
pub struct CursorView<'a> {
    pub cursor: &'a relay_media::Cursor,
    pub space: relay_media::Size,
}
