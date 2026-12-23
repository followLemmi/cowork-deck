//! When the next picture may be made, and how large.
//!
//! A picture nobody has seen yet is replaced by the one after it, never queued: that
//! is what keeps typing usable on a slow connection (ADR-0022). So one is only asked
//! for while few enough bytes are on their way, and how many that is follows from how
//! long they take to be acknowledged.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// As many as the encoder works on at a time.
const BUSY: u8 = 2;

pub struct Flow {
    flight: HashMap<u64, (usize, Instant)>,
    bytes: usize,
    /// How many bytes may be on their way.
    window: f64,
    quickest: Option<Duration>,
    busy: u8,
    last: u64,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow { flight: HashMap::new(), bytes: 0, window: 60e3, quickest: None, busy: 0, last: 0 }
    }
}

impl Flow {
    /// How many bits a second the next picture is to be made for, if one may be.
    pub fn grant(&mut self) -> Option<u32> {
        if self.busy >= BUSY || !(self.flight.is_empty() || (self.bytes as f64) < self.window) {
            return None;
        }
        self.busy += 1;
        let trip = self.quickest.map_or(100.0, |q| q.as_secs_f64() * 1e3).max(20.0);
        Some((self.window * 8e3 / trip * 0.8).clamp(3e5, 12e6) as u32)
    }

    /// The encoder is done with one, whether or not it came to a picture.
    pub fn made(&mut self) {
        self.busy = self.busy.saturating_sub(1);
    }

    /// One that is captured begins with nothing granted.
    pub fn restarted(&mut self) {
        self.busy = 0;
    }

    pub fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    pub fn sent(&mut self, n: u64, bytes: usize, now: Instant) {
        self.flight.insert(n, (bytes, now));
        self.bytes += bytes;
    }

    pub fn arrived(&mut self, n: u64, now: Instant) {
        let full = self.bytes as f64 > self.window / 2.0;
        let Some((bytes, since)) = self.flight.remove(&n) else { return };
        self.bytes -= bytes;
        let trip = now.saturating_duration_since(since);
        let quickest = self.quickest.map_or(trip, |q| q.min(trip));
        self.quickest = Some(quickest);
        // Wider while they come back on time, narrower when they begin to queue.
        if trip > quickest + Duration::from_millis(40) {
            self.window = (self.window * 0.8).max(8e3);
        } else if full {
            self.window = (self.window * 1.15).min(4e6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_connection_gets_fewer_and_smaller_pictures() {
        let mut flow = Flow::default();
        let mut now = Instant::now();
        assert!(flow.grant().is_some() && flow.grant().is_some());
        assert_eq!(flow.grant(), None, "the encoder has enough to do");
        flow.made();
        flow.made();
        let one = flow.next();
        flow.sent(one, 90_000, now);
        assert_eq!(flow.grant(), None, "as much is on its way as may be");
        now += Duration::from_millis(100);
        flow.arrived(one, now);
        let at_first = flow.grant().unwrap();
        flow.made();
        // They begin to queue.
        for _ in 0..12 {
            let n = flow.next();
            flow.sent(n, 20_000, now);
            now += Duration::from_millis(400);
            flow.arrived(n, now);
        }
        let slowed = flow.grant().unwrap();
        flow.made();
        assert!(slowed < at_first, "{slowed} {at_first}");
        // And come back on time again.
        for _ in 0..60 {
            let (a, b) = (flow.next(), flow.next());
            flow.sent(a, 40_000, now);
            flow.sent(b, 40_000, now);
            now += Duration::from_millis(100);
            flow.arrived(a, now);
            flow.arrived(b, now);
        }
        assert!(flow.grant().unwrap() > at_first);
        flow.arrived(999, now);
    }
}
