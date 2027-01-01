//! The hardware task serializes these callbacks. The application's time
//! service decides when enough time has passed to save another reading.
pub struct ClockFloor {
    saved: i64,
    latest: i64,
}

impl ClockFloor {
    pub fn new(saved: i64) -> Self {
        Self { saved, latest: 0 }
    }

    pub fn observe(&mut self, seconds: i64) -> i64 {
        self.latest = self.latest.max(seconds);
        self.latest
    }

    pub fn saved(&self) -> i64 {
        self.saved
    }

    pub fn save(&mut self, seconds: i64, write: impl FnOnce(i64) -> bool) -> bool {
        if seconds > self.saved {
            if !write(seconds) {
                return false;
            }
            self.saved = seconds;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_raises_ram_and_a_failed_write_can_retry() {
        let mut floor = ClockFloor::new(10);
        assert_eq!(floor.observe(floor.saved()), 10);
        assert_eq!(floor.observe(42), 42);
        assert_eq!(floor.observe(3), 42);
        assert_eq!(floor.saved(), 10);
        assert!(!floor.save(81, |_| false));
        assert_eq!(floor.saved(), 10);
        assert!(floor.save(81, |value| value == 81));
        assert!(floor.save(80, |_| panic!("would lower the saved clock")));
        assert_eq!(floor.saved(), 81);
    }
}
