//! Home idle / ambient mode: when the home content should dim.

use std::time::{Duration, Instant};

/// Two BACKs on home closer together than this go straight to ambient.
const DOUBLE_BACK: Duration = Duration::from_millis(800);

/// `idle_minutes == 0` turns the timer off.
pub fn idle_due(idle_minutes: u8, idle_for: Duration) -> bool {
    idle_minutes > 0 && idle_for >= Duration::from_secs(u64::from(idle_minutes) * 60)
}

pub struct Idle {
    last_input: Instant,
    last_back: Option<Instant>,
    /// Entered by double-BACK; holds until the next input.
    forced: bool,
}

impl Idle {
    pub fn new(now: Instant) -> Self {
        Self {
            last_input: now,
            last_back: None,
            forced: false,
        }
    }

    /// Any input: restart the timer and leave ambient.
    pub fn touch_input(&mut self, now: Instant) {
        self.last_input = now;
        self.forced = false;
    }

    /// A BACK on home (already counted by `touch_input`). `true` = it was the
    /// second of a pair, so ambient starts now.
    pub fn back(&mut self, now: Instant) -> bool {
        let double = self
            .last_back
            .is_some_and(|previous| now.duration_since(previous) <= DOUBLE_BACK);
        self.last_back = (!double).then_some(now);
        self.forced = double;
        double
    }

    pub fn is_idle(&self, now: Instant, idle_minutes: u8) -> bool {
        self.forced || idle_due(idle_minutes, now.duration_since(self.last_input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_is_inclusive_and_zero_is_off() {
        let secs = Duration::from_secs;
        assert!(!idle_due(0, secs(24 * 3600)));
        assert!(!idle_due(5, secs(299)));
        assert!(idle_due(5, secs(300)));
        assert!(!idle_due(20, secs(1199)));
    }

    #[test]
    fn input_wakes_and_double_back_forces_ambient() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut idle = Idle::new(start);
        assert!(idle.is_idle(at(300_000), 5));
        idle.touch_input(at(300_000));
        assert!(!idle.is_idle(at(300_001), 5));

        idle.touch_input(at(400_000));
        assert!(!idle.back(at(400_000)));
        idle.touch_input(at(400_900));
        assert!(!idle.back(at(400_900)), "too slow to be a pair");
        idle.touch_input(at(401_700));
        assert!(idle.back(at(401_700)));
        assert!(idle.is_idle(at(401_700), 0), "works with the timer off");
        idle.touch_input(at(401_800));
        assert!(!idle.is_idle(at(401_800), 0));
        assert!(!idle.back(at(401_800)), "a pair is used up");
    }
}
