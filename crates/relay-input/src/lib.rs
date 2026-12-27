//! Transport-independent native input and monitor routing.
//!
//! Native capture and injection are opt-in. The host must authorize the session
//! before starting either. See the crate README for lifecycle and safety rules.
#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("relay-input supports Windows and Linux only");

mod event;
mod gamepad;
mod geometry;
pub use gamepad::{GamepadCapture, GamepadOutput, GamepadState};
mod injection;
pub mod platform;
mod routing;

pub use event::{Button, InputEvent, InputKind, KeyCode, Modifiers, NormalizedPoint, Point, State};
pub use geometry::{Assignment, MonitorLayout, RemoteTarget, denormalize, normalize};
pub use injection::{
    InjectionBackend, InjectionConfig, InjectionSession, ManagedInjection, SessionStats,
};
pub use relay_media::{Display, DisplayId, Rect, Size, enumerate_displays};
pub use routing::{CaptureEvent, RouteAction, Router, Routing, RoutingConfig, SwitchShortcut};

#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("unsupported input operation: {0}")]
    Unsupported(String),
    #[error("native input failed: {0}")]
    Native(String),
    #[error("input queue is full; session must be released")]
    Backpressure,
    #[error("input session has ended")]
    Closed,
    #[error("input session expired")]
    Timeout,
}

pub type Result<T> = std::result::Result<T, InputError>;
