use crate::{MediaError, RawFrame, Rect, Result, Size};
use std::time::Duration;

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{GpuCaptureSession, GpuFrame};
#[cfg(target_os = "linux")]
mod x11;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DisplayId(pub String);

#[derive(Clone, Debug)]
pub struct Display {
    pub id: DisplayId,
    pub name: String,
    pub size: Size,
    pub bounds: Rect,
    pub refresh_hz: Option<f64>,
    pub adapter: String,
}

/// Native acquisition counters, before and after the capture rate limit.
#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureStatistics {
    pub updates: u64,
    pub rate_limited: u64,
    /// Number of acquisitions delayed while all GPU output textures were leased.
    pub pool_dropped: u64,
}

/// Sessions are owned by their calling thread. A timeout without an update returns None.
pub trait CaptureSession {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>>;
    /// Limit work before readback when the backend supports it. False means
    /// the caller must pace delivered frames itself.
    fn set_frame_rate_limit(&mut self, _fps: u32) -> Result<bool> {
        Ok(false)
    }
    fn capture_statistics(&self) -> Option<CaptureStatistics> {
        None
    }
    /// Idempotent. The session cannot be resumed after stopping.
    fn stop(&mut self);
}

#[cfg(any(windows, test))]
pub(crate) struct CaptureRateLimiter {
    period: u64,
    next: Option<u64>,
}

#[cfg(any(windows, test))]
impl CaptureRateLimiter {
    pub(crate) fn new(fps: u32) -> Result<Self> {
        if !(1..=240).contains(&fps) {
            return Err(MediaError::InvalidConfig(
                "capture fps must be 1..=240".into(),
            ));
        }
        Ok(Self {
            period: 1_000_000 / u64::from(fps),
            next: None,
        })
    }

    pub(crate) fn wait_micros(&self, now: u64) -> u64 {
        self.next
            .unwrap_or(now)
            .saturating_sub(now.saturating_add((self.period / 8).min(1000)))
    }

    pub(crate) fn accept(&mut self, now: u64) -> bool {
        let due = self.next.unwrap_or(now);
        if self.wait_micros(now) != 0 {
            return false;
        }
        self.next = Some(if now > due.saturating_add(self.period) {
            now.saturating_add(self.period)
        } else {
            due.saturating_add(self.period)
        });
        true
    }
}

/// Retain one native acquisition until it can be delivered. A pacing timeout
/// must not discard the final update of an otherwise idle desktop.
#[cfg(any(windows, test))]
pub(crate) struct DeferredFrame<T>(Option<T>);

#[cfg(any(windows, test))]
impl<T> DeferredFrame<T> {
    pub(crate) fn new() -> Self {
        Self(None)
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn hold(&mut self, frame: T) {
        assert!(self.0.is_none(), "a native frame is already held");
        self.0 = Some(frame);
    }

    pub(crate) fn wait(&self, limiter: Option<&CaptureRateLimiter>, now: u64) -> Duration {
        if self.is_pending() {
            Duration::from_micros(limiter.map_or(0, |limit| limit.wait_micros(now)))
        } else {
            Duration::ZERO
        }
    }

    pub(crate) fn take_due(
        &mut self,
        limiter: &mut Option<CaptureRateLimiter>,
        now: u64,
    ) -> Option<T> {
        if !self.is_pending() || limiter.as_mut().is_some_and(|limit| !limit.accept(now)) {
            return None;
        }
        self.0.take()
    }
}

/// Reuse a CPU image for a cursor-only update only when its protection state
/// agrees with the current DXGI frame.
#[cfg(any(windows, test))]
pub(crate) fn can_reuse_pixels(present_time: i64, cached_protected: bool, protected: bool) -> bool {
    present_time == 0 && cached_protected == protected
}

pub fn enumerate_displays() -> Result<Vec<Display>> {
    #[cfg(windows)]
    return windows::enumerate();
    #[cfg(target_os = "linux")]
    return x11::enumerate();
    #[allow(unreachable_code)]
    Err(MediaError::Unsupported(
        "only Windows and Linux are supported".into(),
    ))
}

pub fn open_capture(id: &DisplayId) -> Result<Box<dyn CaptureSession>> {
    #[cfg(windows)]
    return Ok(Box::new(windows::Session::open(id)?));
    #[cfg(target_os = "linux")]
    return Ok(Box::new(x11::Session::open(id)?));
    #[allow(unreachable_code)]
    Err(MediaError::Unsupported(
        "only Windows and Linux are supported".into(),
    ))
}

/// Request a monitor through the desktop portal. The user selects it in the compositor's dialog.
/// The returned stream is scaled to the requested pixel size.
pub fn open_wayland_capture(size: Size, fps: u32) -> Result<(Display, Box<dyn CaptureSession>)> {
    #[cfg(target_os = "linux")]
    {
        let session = wayland::Session::open(size, fps)?;
        let display = session.display().clone();
        return Ok((display, Box::new(session)));
    }
    #[allow(unreachable_code)]
    {
        let _ = (size, fps);
        Err(MediaError::Unsupported(
            "the screen cast portal requires Linux".into(),
        ))
    }
}

/// Rotate a tightly packed BGRA surface clockwise into desktop coordinates.
#[cfg(any(windows, test))]
pub(crate) fn rotate_bgra(pixels: Vec<u8>, size: Size, quarter_turns: u8) -> (Vec<u8>, Size) {
    let turns = quarter_turns % 4;
    if turns == 0 {
        return (pixels, size);
    }
    let out_size = if turns.is_multiple_of(2) {
        size
    } else {
        Size {
            width: size.height,
            height: size.width,
        }
    };
    let mut output = vec![0; pixels.len()];
    for y in 0..size.height {
        for x in 0..size.width {
            let (dx, dy) = match turns {
                1 => (size.height - 1 - y, x),
                2 => (size.width - 1 - x, size.height - 1 - y),
                _ => (y, size.width - 1 - x),
            };
            let src = (y as usize * size.width as usize + x as usize) * 4;
            let dst = (dy as usize * out_size.width as usize + dx as usize) * 4;
            output[dst..dst + 4].copy_from_slice(&pixels[src..src + 4]);
        }
    }
    (output, out_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotates_rectangular_surface() {
        let pixels: Vec<u8> = (0..6).flat_map(|v| [v, 0, 0, 255]).collect();
        let (rotated, size) = rotate_bgra(
            pixels.clone(),
            Size {
                width: 3,
                height: 2,
            },
            1,
        );
        assert_eq!(
            size,
            Size {
                width: 2,
                height: 3
            }
        );
        assert_eq!(
            rotated
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0])
                .collect::<Vec<_>>(),
            [3, 0, 4, 1, 5, 2]
        );
        let (original, _) = rotate_bgra(rotated, size, 3);
        assert_eq!(original, pixels);
    }

    #[test]
    fn capture_rate_limit_tolerates_jitter_and_skips_backlog() {
        assert!(CaptureRateLimiter::new(0).is_err());
        let mut limiter = CaptureRateLimiter::new(60).unwrap();
        assert!(limiter.accept(0));
        assert!(!limiter.accept(8_000));
        assert!(limiter.accept(16_400));
        assert!(limiter.accept(1_000_000));
        assert!(!limiter.accept(1_001_000));
    }

    #[test]
    fn deferred_frame_survives_timeouts_and_is_delivered_once() {
        let mut limiter = Some(CaptureRateLimiter::new(60).unwrap());
        assert!(limiter.as_mut().unwrap().accept(0));
        let mut deferred = DeferredFrame::new();
        deferred.hold("last desktop and cursor");
        assert_eq!(
            deferred.wait(limiter.as_ref(), 8_000),
            Duration::from_micros(7_666)
        );
        assert_eq!(deferred.take_due(&mut limiter, 8_000), None);
        assert!(deferred.is_pending());
        assert_eq!(deferred.take_due(&mut limiter, 15_665), None);
        assert_eq!(
            deferred.take_due(&mut limiter, 15_666),
            Some("last desktop and cursor")
        );
        assert!(!deferred.is_pending());
        assert_eq!(deferred.take_due(&mut limiter, 33_334), None);
    }

    #[test]
    fn protected_state_changes_invalidate_cached_pixels() {
        assert!(can_reuse_pixels(0, false, false));
        assert!(can_reuse_pixels(0, true, true));
        assert!(!can_reuse_pixels(0, false, true));
        assert!(!can_reuse_pixels(0, true, false));
        assert!(!can_reuse_pixels(1, false, false));
    }

    #[test]
    fn deferred_frame_without_pacing_is_immediately_available() {
        let mut deferred = DeferredFrame::new();
        let mut limiter = None;
        deferred.hold(7);
        assert_eq!(deferred.wait(None, 0), Duration::ZERO);
        assert_eq!(deferred.take_due(&mut limiter, 0), Some(7));
    }
}
