//! Native presentation and a bounded, transport-independent local media pipeline.
#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("relay-render supports Windows and Linux only");

mod geometry;
mod input;
mod overlay;
#[cfg(feature = "native-ffmpeg")]
pub mod pipeline;
mod platform;
pub mod stream;

pub use geometry::{ScaleMode, Viewport};
pub use input::{ViewInputRouter, map_routing};
#[cfg(windows)]
pub use platform::WindowInput;
pub use platform::{CursorView, NativeRenderer, RenderConfig, WindowMode};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("invalid renderer configuration: {0}")]
    Invalid(String),
    #[error("native presentation failed: {0}")]
    Native(String),
    #[error("stream failed at {stage}: {detail}")]
    Stream { stage: &'static str, detail: String },
    #[error("stream has closed")]
    Closed,
    #[error(transparent)]
    Media(#[from] relay_media::MediaError),
    #[error(transparent)]
    Input(#[from] relay_input::InputError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, RenderError>;

/// Time spent submitting a frame to the native presentation API. This is
/// distinct from scanout and compositor latency.
#[derive(Clone, Copy, Debug, Default)]
pub struct Presentation {
    pub submit_latency: std::time::Duration,
}
