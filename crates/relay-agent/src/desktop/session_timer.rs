//! Keep short capture and input deadlines accurate only during a live session.
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};

pub(super) struct SessionTimer;

impl SessionTimer {
    pub(super) fn request() -> Option<Self> {
        // SAFETY: winmm takes a scalar period. Each success owns one matching
        // release, including when a session future is cancelled.
        let result = unsafe { timeBeginPeriod(1) };
        if result != 0 {
            tracing::warn!(result, "Using default Windows timer resolution");
            return None;
        }
        Some(Self)
    }
}
impl Drop for SessionTimer {
    fn drop(&mut self) {
        // SAFETY: matches the successful request in the constructor.
        let result = unsafe { timeEndPeriod(1) };
        if result != 0 {
            tracing::warn!(result, "Failed to release session timer");
        }
    }
}
