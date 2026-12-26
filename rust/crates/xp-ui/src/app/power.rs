#![forbid(unsafe_code)]
//! Classify physical power contacts before activity input is dispatched.
use super::input::HomeAction;

#[derive(Default, PartialEq, Eq)]
enum Contact {
    #[default]
    Normal,
    Suppressed,
    LongOnly,
}

#[derive(Default)]
pub struct PowerButton {
    contact: Contact,
    pending: Option<u32>,
    deferred_sleep: bool,
    pub frame: PowerFrame,
}

#[derive(Default, Clone, Copy)]
pub struct PowerFrame {
    pub consumed: bool,
    pub hold_sleep: bool,
    pub click_sleep: bool,
    pub single: bool,
}

pub struct Sample {
    pub now: u32,
    pub held: bool,
    pub physical: bool,
    pub released: bool,
    pub shared_release: bool,
    pub duration: u32,
    pub down: bool,
}

impl PowerButton {
    pub fn begin(&mut self, held: bool, suppress: bool) {
        *self = Self::default();
        self.contact = match (held, suppress) {
            (false, _) => Contact::Normal,
            (true, true) => Contact::Suppressed,
            (true, false) => Contact::LongOnly,
        };
    }

    pub fn suppressed(&self) -> bool {
        self.contact == Contact::Suppressed
    }

    // A 301–400 ms release is a single click even inside a double-click window.
    fn click(&mut self, sample: &Sample, short_release: bool) -> Option<bool> {
        if (sample.held || short_release) && sample.duration > 300 {
            self.pending = None;
            return (short_release && sample.duration <= 400).then_some(false);
        }
        if self
            .pending
            .is_some_and(|at| sample.now.wrapping_sub(at) > 500)
        {
            self.pending = short_release.then_some(sample.now);
            return Some(false);
        }
        if !short_release {
            return None;
        }
        if self.pending.take().is_some() {
            return Some(true);
        }
        self.pending = Some(sample.now);
        None
    }

    pub fn update(
        &mut self,
        sample: Sample,
        threshold: u32,
        short: u8,
        double: u8,
        defer: bool,
    ) -> HomeAction {
        let held = sample.held || sample.physical;
        let released = sample.released || sample.shared_release;
        if (held || released) && sample.duration > 400 && self.contact == Contact::Normal {
            self.contact = Contact::LongOnly;
        }
        let short_release = sample.released && self.contact == Contact::Normal;
        self.frame = PowerFrame {
            consumed: released && self.contact != Contact::Normal,
            hold_sleep: (held || released) && !self.suppressed() && sample.duration > threshold,
            ..Default::default()
        };
        if released || !held {
            self.contact = Contact::Normal;
        }
        if sample.held && sample.down {
            self.begin(true, true);
            return HomeAction::Ignore;
        }
        let mut action = HomeAction::Ignore;
        if double != 0 && !sample.down && !self.suppressed() && !self.frame.consumed {
            if let Some(is_double) = self.click(&sample, short_release) {
                self.frame.single = !is_double;
                action = match if is_double { double } else { short } {
                    1 => {
                        self.frame.click_sleep = true;
                        HomeAction::Ignore
                    }
                    2 => HomeAction::NextPage,
                    3 => HomeAction::Refresh,
                    4 => HomeAction::Footnotes,
                    5 => HomeAction::Confirm,
                    6 => HomeAction::CreateClipping,
                    7 => HomeAction::Bookmark,
                    8 => HomeAction::Sync,
                    9 => HomeAction::ReaderMenu,
                    10 => HomeAction::ToggleFrontlight,
                    _ => HomeAction::Ignore,
                };
            }
        } else {
            self.pending = None;
            if double == 0 && short_release {
                self.frame.single = true;
                action = match short {
                    7 => HomeAction::Bookmark,
                    8 => HomeAction::Sync,
                    9 => HomeAction::ReaderMenu,
                    _ => HomeAction::Ignore,
                };
            }
        }
        if defer {
            self.deferred_sleep |= self.frame.click_sleep;
        } else {
            self.frame.click_sleep |= core::mem::take(&mut self.deferred_sleep);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(now: u32, duration: u32) -> Sample {
        Sample {
            now,
            duration,
            held: false,
            physical: false,
            released: true,
            shared_release: false,
            down: false,
        }
    }

    #[test]
    fn wake_restart_and_screenshot_releases_are_consumed() {
        let mut power = PowerButton::default();
        for suppress in [false, true] {
            power.begin(true, suppress);
            power.update(release(500, 401), 400, 1, 10, false);
            assert!(power.frame.consumed);
            assert_eq!(power.frame.hold_sleep, !suppress);
        }
        power.update(
            Sample {
                held: true,
                down: true,
                released: false,
                ..release(0, 20)
            },
            400,
            1,
            10,
            false,
        );
        assert!(power.suppressed());
        power.update(release(100, 50), 400, 1, 10, false);
        assert!(power.frame.consumed && !power.frame.click_sleep);
    }

    #[test]
    fn shared_confirm_and_a4_hold_boundaries() {
        let mut power = PowerButton::default();
        power.begin(true, true);
        power.update(
            Sample {
                shared_release: true,
                released: false,
                ..release(100, 0)
            },
            400,
            7,
            0,
            false,
        );
        assert!(power.frame.consumed && !power.suppressed());
        for duration in [400, 401, 800, 801] {
            let action = power.update(release(1000, duration), 800, 7, 0, false);
            assert_eq!(power.frame.consumed, duration > 400);
            assert_eq!(power.frame.hold_sleep, duration > 800);
            assert_eq!(action == HomeAction::Bookmark, duration == 400);
        }
    }

    #[test]
    fn paper_mono_boot_guard_discards_delayed_zero_duration_click() {
        let mut power = PowerButton::default();
        let mut frame = |now: u32, released: bool| {
            power.update(
                Sample {
                    released,
                    ..release(now, 0)
                },
                400,
                1,
                10,
                false,
            );
            if now < 7200 {
                power.begin(false, false);
            }
            power.frame.click_sleep
        };
        assert!(!frame(7020, true));
        assert!(!frame(7521, false));
        assert!(!frame(7620, true));
        assert!(frame(8121, false));
    }

    #[test]
    fn single_double_timeout_wrap_and_transfer() {
        let mut power = PowerButton::default();
        let mut step = |s| power.update(s, 400, 5, 10, false);
        assert_eq!(step(release(u32::MAX - 200, 100)), HomeAction::Ignore);
        assert_eq!(step(release(299, 300)), HomeAction::ToggleFrontlight);
        assert_eq!(step(release(600, 301)), HomeAction::Confirm);
        assert_eq!(step(release(1000, 50)), HomeAction::Ignore);
        assert_eq!(step(release(1501, 50)), HomeAction::Confirm);
        assert_eq!(step(release(1600, 50)), HomeAction::ToggleFrontlight);
        power.update(release(2000, 301), 10, 1, 10, true);
        power.update(release(2200, 40), 10, 1, 10, false);
        assert!(power.frame.click_sleep);
        power.update(release(2300, 40), 10, 1, 10, false);
        assert!(!power.frame.click_sleep);
    }
}
