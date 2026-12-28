//! Shared, weighted video bandwidth limits for simultaneously hosted displays.
use relay_media::Size;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoProfile {
    #[default]
    Automatic,
    Economy,
    Balanced,
    HighRefresh,
    UltraHd,
}

impl VideoProfile {
    /// Avoid generating frames above the source refresh rate. Automatic
    /// high refresh is limited to direct, at-most-1080p desktops.
    pub(super) fn capture_settings(
        self,
        size: Size,
        refresh: Option<f64>,
        direct: bool,
    ) -> (u32, u32, u8) {
        let hz = refresh
            .filter(|v| v.is_finite() && *v >= 24.)
            .map(|v| v.round() as u32);
        let automatic = self == Self::Automatic
            && direct
            && u64::from(size.width) * u64::from(size.height) <= 1920 * 1080
            && hz.is_some_and(|v| v > 60);
        let profile = if automatic { Self::HighRefresh } else { self };
        let (default, rate, weight) = profile.settings(size);
        let cap = if profile == Self::HighRefresh {
            144
        } else {
            default
        };
        (hz.unwrap_or(default).min(cap), rate, weight)
    }

    pub(super) fn settings(self, size: Size) -> (u32, u32, u8) {
        let pixels = u64::from(size.width) * u64::from(size.height);
        let class = if pixels >= 3840 * 2160 {
            2
        } else if pixels > 1920 * 1080 {
            1
        } else {
            0
        };
        match self {
            Self::Automatic | Self::Balanced => {
                (60, [12_000_000, 24_000_000, 45_000_000][class], 2)
            }
            Self::Economy => (30, [4_000_000, 7_000_000, 12_000_000][class], 1),
            Self::HighRefresh => (120, [25_000_000, 40_000_000, 70_000_000][class], 3),
            Self::UltraHd => (60, [25_000_000, 35_000_000, 60_000_000][class], 3),
        }
    }
}

#[derive(Debug)]
struct State {
    total: u32,
    next_id: u64,
    streams: BTreeMap<u64, (u32, u8)>,
}

/// A budget shared by the desktop sessions of one Relay instance.
#[derive(Clone, Debug)]
pub struct BandwidthBudget(Arc<Mutex<State>>);

impl Default for BandwidthBudget {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            total: 80_000_000,
            next_id: 0,
            streams: BTreeMap::new(),
        })))
    }
}

impl BandwidthBudget {
    /// Set a total target between 10 and 200 Mbit/s.
    pub fn new(total: u32) -> Result<Self, &'static str> {
        if !(10_000_000..=200_000_000).contains(&total) {
            return Err("invalid bandwidth budget");
        }
        Ok(Self(Arc::new(Mutex::new(State {
            total,
            next_id: 0,
            streams: BTreeMap::new(),
        }))))
    }

    pub(super) fn reserve(&self, cap: u32, weight: u8) -> Result<Lease, &'static str> {
        if !(100_000..=200_000_000).contains(&cap) || !(1..=3).contains(&weight) {
            return Err("invalid stream budget");
        }
        let mut state = self.0.lock().map_err(|_| "bandwidth budget unavailable")?;
        if state.streams.len() >= 16 {
            return Err("at most 16 hosted streams are supported");
        }
        let id = state.next_id;
        state.next_id = id.checked_add(1).ok_or("bandwidth lease limit reached")?;
        state.streams.insert(id, (cap, weight));
        Ok(Lease {
            budget: self.clone(),
            id,
        })
    }
}

/// Weighted max-min allocation redistributes capacity left by low-rate streams.
fn allocation(state: &State, target: u64) -> u32 {
    let mut remaining = u64::from(state.total);
    let mut streams: Vec<_> = state
        .streams
        .iter()
        .map(|(&id, &(cap, weight))| (id, u64::from(cap), u64::from(weight)))
        .collect();
    loop {
        let weight: u64 = streams.iter().map(|s| s.2).sum();
        if weight == 0 {
            return 0;
        }
        let capped: Vec<_> = streams
            .iter()
            .filter(|s| s.1 * weight <= remaining * s.2)
            .copied()
            .collect();
        if capped.is_empty() {
            return streams
                .iter()
                .find(|s| s.0 == target)
                .map_or(0, |s| (remaining * s.2 / weight) as u32);
        }
        for (id, cap, _) in &capped {
            if *id == target {
                return *cap as u32;
            }
            remaining -= cap;
        }
        streams.retain(|s| !capped.iter().any(|c| c.0 == s.0));
    }
}

pub(super) struct Lease {
    budget: BandwidthBudget,
    id: u64,
}
impl Lease {
    pub fn limit(&self) -> Result<u32, &'static str> {
        let state = self
            .budget
            .0
            .lock()
            .map_err(|_| "bandwidth budget unavailable")?;
        Ok(allocation(&state, self.id))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.budget.0.lock() {
            state.streams.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shares_capacity_by_priority_and_releases_it() {
        let budget = BandwidthBudget::new(12_000_000).unwrap();
        let economy = budget.reserve(4_000_000, 1).unwrap();
        let high = budget.reserve(20_000_000, 3).unwrap();
        assert_eq!(economy.limit().unwrap(), 3_000_000);
        assert_eq!(high.limit().unwrap(), 9_000_000);
        drop(economy);
        assert_eq!(high.limit().unwrap(), 12_000_000);
        let small = budget.reserve(1_000_000, 1).unwrap();
        assert_eq!(small.limit().unwrap(), 1_000_000);
        assert_eq!(high.limit().unwrap(), 11_000_000);
    }
    #[test]
    fn refresh_caps_follow_source_and_path() {
        let hd = Size::new(1920, 1080).unwrap();
        let auto = VideoProfile::Automatic;
        for (hz, expected) in [
            (59.94, 60),
            (75., 75),
            (120., 120),
            (143.98, 144),
            (240., 144),
            (f64::NAN, 60),
        ] {
            assert_eq!(auto.capture_settings(hd, Some(hz), true).0, expected);
        }
        assert_eq!(auto.capture_settings(hd, Some(144.), false).0, 60);
        assert_eq!(
            auto.capture_settings(Size::new(3840, 2160).unwrap(), Some(144.), true)
                .0,
            60
        );
        assert_eq!(
            VideoProfile::HighRefresh
                .capture_settings(hd, Some(144.), true)
                .0,
            144
        );
        assert_eq!(
            VideoProfile::Economy
                .capture_settings(hd, Some(144.), true)
                .0,
            30
        );
    }
    #[test]
    fn profiles_scale_with_resolution_and_bound_streams() {
        let hd = Size::new(1920, 1080).unwrap();
        let uhd = Size::new(3840, 2160).unwrap();
        assert_eq!(VideoProfile::HighRefresh.settings(hd).0, 120);
        assert!(VideoProfile::Automatic.settings(uhd).1 > VideoProfile::Automatic.settings(hd).1);
        assert!(BandwidthBudget::new(0).is_err());
        let budget = BandwidthBudget::default();
        let leases: Vec<_> = (0..16)
            .map(|_| budget.reserve(1_000_000, 1).unwrap())
            .collect();
        assert!(budget.reserve(1_000_000, 1).is_err());
        drop(leases);
        assert!(budget.reserve(1_000_000, 1).is_ok());
    }
}
