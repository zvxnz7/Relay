//! Native backends. Opening a backend is an explicit host decision.
use crate::{RemoteTarget, Routing};
use std::{sync::Arc, time::Duration};

#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(windows)]
pub use windows::{NativeCapture, WindowsInjector};
#[cfg(target_os = "linux")]
pub use x11::{X11Capture, X11Capture as NativeCapture, X11Injector};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureMode {
    /// Observe routing for diagnostics. Never forward these events to a live target.
    #[default]
    Observe,
    /// Explicitly allow suppression while a remote monitor is active.
    RouteAndSuppress,
}

#[derive(Clone, Copy, Debug)]
pub struct CaptureOptions {
    pub mode: CaptureMode,
    pub lease_timeout: Duration,
    pub queue_capacity: usize,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            mode: CaptureMode::Observe,
            lease_timeout: Duration::from_secs(2),
            queue_capacity: 512,
        }
    }
}

impl CaptureOptions {
    pub(crate) fn validate(self) -> crate::Result<()> {
        if self.lease_timeout < Duration::from_millis(100)
            || self.lease_timeout > Duration::from_secs(30)
            || !(1..=4096).contains(&self.queue_capacity)
        {
            return Err(crate::InputError::Invalid(
                "invalid capture lease or queue capacity".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureEnd {
    Stopped,
    Emergency,
    Timeout,
    Backpressure,
    TopologyChanged,
    NativeFailure,
}

#[derive(Clone, Debug)]
pub enum CaptureNotice {
    Routing(Routing),
    /// Discard queued input and reliably release the last delivered target, if any.
    Ended {
        reason: CaptureEnd,
        release: Option<Arc<RemoteTarget>>,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureStats {
    pub received: u64,
    pub ignored_injected: u64,
    pub dropped_motion: u64,
    pub coalesced: u64,
    pub callback_ns: u64,
}

#[derive(Clone, Debug)]
pub struct Capabilities {
    pub backend: &'static str,
    pub capture: bool,
    pub suppression: bool,
    pub injection: bool,
    pub detail: &'static str,
}

/// Probe desktop APIs without starting capture or injecting input.
/// Session creation still checks permissions and the selected display.
pub fn capabilities() -> Vec<Capabilities> {
    #[cfg(windows)]
    {
        let mut point: windows_sys::Win32::Foundation::POINT = unsafe { std::mem::zeroed() };
        let desktop =
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) != 0 }
                && crate::enumerate_displays().is_ok_and(|displays| !displays.is_empty());
        vec![Capabilities {
            backend: "Windows SendInput / low-level hooks",
            capture: desktop,
            suppression: desktop,
            injection: desktop,
            detail: "Interactive desktop required. Hook and UIPI permissions are checked when used",
        }]
    }
    #[cfg(target_os = "linux")]
    {
        let (capture, injection) = x11::probe();
        vec![
            Capabilities {
                backend: "X11 XInput2 / XTest",
                capture,
                suppression: false,
                injection,
                detail: "Requires an authorized X11 server with XInput2 and XTest",
            },
            Capabilities {
                backend: "Wayland RemoteDesktop / libei",
                capture: false,
                suppression: false,
                injection: false,
                detail: "Portal consent and compositor support required; backend not implemented",
            },
        ]
    }
}
