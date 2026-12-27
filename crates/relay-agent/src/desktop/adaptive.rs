//! Conservative bitrate adjustments for the measured internet path.

const MIN: u32 = 1_500_000;
const MAX: u32 = 12_000_000;

pub(super) struct AdaptiveRate {
    rate: u32,
    baseline: Option<u64>,
    path: String,
    congested: u8,
    healthy: u8,
}

impl Default for AdaptiveRate {
    fn default() -> Self {
        Self {
            rate: MAX,
            baseline: None,
            path: String::new(),
            congested: 0,
            healthy: 0,
        }
    }
}

impl AdaptiveRate {
    /// Sample every two seconds. Return a new target only when it changes.
    pub fn observe(&mut self, path: &str, rtt_ms: Option<u64>) -> Option<u32> {
        let rtt = rtt_ms?;
        if !matches!(path, "direct" | "relay") {
            return None;
        }
        let old = self.rate;
        if self.path != path {
            self.path = path.into();
            self.baseline = Some(rtt);
            self.congested = 0;
            self.healthy = 0;
            self.rate = if path == "relay" {
                self.rate.min(6_000_000)
            } else {
                self.rate
            };
        } else {
            let baseline = self.baseline.map_or(rtt, |old| old.min(rtt));
            self.baseline = Some(baseline);
            if rtt > baseline.saturating_add((baseline / 2).max(20)) {
                self.congested = self.congested.saturating_add(1);
                self.healthy = 0;
                if self.congested >= 2 {
                    self.rate = (self.rate * 3 / 4).max(MIN);
                    self.congested = 0;
                }
            } else {
                self.congested = 0;
                self.healthy = self.healthy.saturating_add(1);
                if self.healthy >= 10 {
                    self.rate = self.rate.saturating_add(750_000).min(MAX);
                    self.healthy = 0;
                }
            }
        }
        (old != self.rate).then_some(self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_off_on_sustained_rtt_and_recovers_slowly() {
        let mut rate = AdaptiveRate::default();
        assert_eq!(rate.observe("relay", Some(80)), Some(6_000_000));
        assert_eq!(rate.observe("relay", Some(150)), None);
        assert_eq!(rate.observe("relay", Some(150)), Some(4_500_000));
        for _ in 0..9 {
            assert_eq!(rate.observe("relay", Some(80)), None);
        }
        assert_eq!(rate.observe("relay", Some(80)), Some(5_250_000));
        assert_eq!(rate.observe("connecting", None), None);
    }
}
