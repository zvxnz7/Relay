//! Transport-independent desktop capture and low-latency H.264 processing.
//!
//! Capture timestamps are monotonic microseconds relative to the capture session.
//! See the crate README for process dependencies and lifecycle requirements.

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("relay-media supports Windows and Linux only");

mod capture;
mod codec;
mod frame;
#[cfg(windows)]
pub mod gpu;
mod persistent_display;
mod queue;

pub use capture::{
    CaptureSession, CaptureStatistics, Display, DisplayId, enumerate_displays, open_capture,
    open_wayland_capture,
};
#[cfg(windows)]
pub use capture::{GpuCaptureSession, GpuFrame};
pub use codec::{
    AdvancedEncoder, CodecConfig, DecodedFrame, Decoder, DecoderBackend, EncodedFrame, Encoder,
    EncoderChoice, EncoderConfig, EncoderInfo, EncoderKind, EncoderStats, VideoCodec,
    configure_bundled_ffmpeg, decoder_codecs, list_encoders, probe_encoder,
};
#[cfg(all(feature = "native-ffmpeg", windows))]
pub use codec::{D3d11Frame, NativeGpuEncoder};
#[cfg(feature = "native-ffmpeg")]
pub use codec::{NativeDecodedFrame, NativeDecoder, NativeEncoder, native_encoder_capabilities};
pub use frame::{Cursor, CursorShape, CursorShapeKind, MediaTime, RawFrame, Rect, Size};
pub use persistent_display::display_persistence_key;
pub use queue::LatestQueue;

/// Errors are deliberately independent of any UI or transport error type.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("invalid media configuration: {0}")]
    InvalidConfig(String),
    #[error("unsupported media operation: {0}")]
    Unsupported(String),
    #[error("capture failed: {0}")]
    Capture(String),
    #[error("codec failed: {0}")]
    Codec(String),
    #[error("media session is closed")]
    Closed,
    #[error("media output was not drained fast enough")]
    Backpressure,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, MediaError>;
