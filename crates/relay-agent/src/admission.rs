//! Bounded admission for unauthenticated QUIC connections.
use std::{
    collections::HashMap,
    net::IpAddr,
    time::{Duration, Instant},
};

const MAX_SOURCES: usize = 1024;
const SOURCE_EXPIRY: Duration = Duration::from_secs(60);

struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl Bucket {
    fn new(capacity: f64, now: Instant) -> Self {
        Self {
            tokens: capacity,
            updated: now,
        }
    }

    fn take(&mut self, now: Instant, capacity: f64, per_second: f64) -> bool {
        let elapsed = now.saturating_duration_since(self.updated).as_secs_f64();
        self.tokens = (self.tokens + elapsed * per_second).min(capacity);
        self.updated = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

pub(crate) struct Admission {
    global: Bucket,
    sources: HashMap<IpAddr, Bucket>,
    last_sweep: Instant,
}

impl Admission {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            global: Bucket::new(128.0, now),
            sources: HashMap::new(),
            last_sweep: now,
        }
    }

    pub(crate) fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if now.saturating_duration_since(self.last_sweep) >= SOURCE_EXPIRY {
            self.sources
                .retain(|_, bucket| now.saturating_duration_since(bucket.updated) < SOURCE_EXPIRY);
            self.last_sweep = now;
        }
        if let Some(source) = self.sources.get_mut(&ip) {
            return source.take(now, 32.0, 4.0) && self.global.take(now, 128.0, 20.0);
        }
        if self.sources.len() >= MAX_SOURCES || !self.global.take(now, 128.0, 20.0) {
            return false;
        }
        let mut source = Bucket::new(32.0, now);
        let allowed = source.take(now, 32.0, 4.0);
        self.sources.insert(ip, source);
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_sources_and_refills() {
        let now = Instant::now();
        let ip = "127.0.0.1".parse().unwrap();
        let mut admission = Admission::new(now);
        for _ in 0..32 {
            assert!(admission.allow(ip, now));
        }
        assert!(!admission.allow(ip, now));
        assert!(admission.allow(ip, now + Duration::from_secs(1)));
    }

    #[test]
    fn bounds_source_table_and_reclaims_expired_entries() {
        let now = Instant::now();
        let mut admission = Admission::new(now);
        for index in 0..MAX_SOURCES {
            let ip = IpAddr::from([10, (index >> 8) as u8, index as u8, 1]);
            assert!(admission.allow(ip, now + Duration::from_millis(index as u64 * 50)));
        }
        let other = "192.0.2.1".parse().unwrap();
        assert!(!admission.allow(other, now + Duration::from_secs(52)));
        assert!(admission.allow(other, now + SOURCE_EXPIRY * 2));
        assert_eq!(admission.sources.len(), 1);
    }
}
