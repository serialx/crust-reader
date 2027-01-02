//! C3 wake admission. The contact is sampled before mounting the card.
//! Only the saved settings can decide whether a released contact was a click.
use crate::keys::{Frame, Keys, Sample};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    Power,
    Flash,
    Usb,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Park,
    Splash,
    Retain,
}

#[derive(Clone, Copy)]
pub struct Boot {
    pub cause: Wake,
    pub verified: bool,
    pub keys: Frame,
}

impl Boot {
    pub fn start(&self, click: bool, show_boot_screen: bool) -> Start {
        match self.cause {
            Wake::Usb => Start::Park,
            Wake::Power if !self.verified && !click => Start::Park,
            Wake::Power if !show_boot_screen => Start::Retain,
            _ => Start::Splash,
        }
    }
}

// The same debounce and uptime limits as xp_hal_verify_wake. Sample both
// ladders during debounce so Up (recovery) and Back (Home) survive the wait.
pub struct Verify {
    start: u32,
    pressed: bool,
    frame: Frame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    SampleAgain,
    WaitForHold,
    Done(bool),
}

impl Verify {
    pub fn new(now: u32, pressed: bool) -> Self {
        Self {
            start: now,
            pressed,
            frame: Frame::default(),
        }
    }

    pub fn sample(&mut self, keys: &mut Keys, sample: Sample, now: u32) -> Check {
        self.frame = keys.sample(sample, now);
        if now.wrapping_sub(self.start) < 10 || keys.pending() {
            return Check::SampleAgain;
        }
        self.contact(sample.power, now)
    }

    pub fn contact(&self, down: bool, uptime: u32) -> Check {
        if !self.pressed || !down {
            Check::Done(false)
        } else if uptime < 400 {
            Check::WaitForHold
        } else {
            Check::Done(true)
        }
    }

    pub fn finish(self, verified: bool) -> Boot {
        Boot {
            cause: Wake::Power,
            verified,
            keys: self.frame,
        }
    }
}

/// X4 GPIO0 sees half the cell voltage. Use the SDK's midpoints and feed
/// the resulting notches to the application's existing ten-sample filter.
/// The checked ADC path reports 0% on failure (BatteryMonitor.cpp:822,1158).
pub fn divider_percent(millivolts: Option<u16>) -> u16 {
    const CELL: [u16; 11] = [
        3450, 3680, 3740, 3770, 3790, 3820, 3870, 3920, 3980, 4060, 4200,
    ];
    let cell = millivolts.unwrap_or(0).saturating_mul(2);
    10 * CELL
        .windows(2)
        .take_while(|p| cell >= (p[0] + p[1]) / 2)
        .count() as u16
}

#[cfg(feature = "preview")]
/// lib/hal/HalGPIO.cpp:364-373 and src/main.cpp:1015-1046.
/// The seven drive boards must stay reachable after USB restarts.
#[derive(Clone, Copy)]
pub enum PreviewWake {
    SerialOnly,
    Drive,
    ManagedButton,
    Picco { plugged: bool },
}

#[cfg(feature = "preview")]
impl Boot {
    pub fn preview_start(&self, board: PreviewWake, click: bool, splash: bool) -> Start {
        use PreviewWake::*;
        match (self.cause, board) {
            (Wake::Usb, Drive | ManagedButton | Picco { .. }) => Start::Splash,
            (Wake::Power, ManagedButton | Picco { plugged: true }) => self.start(true, splash),
            _ => self.start(click, splash),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_accepted_button_can_skip_the_splash() {
        for cause in [Wake::Power, Wake::Usb, Wake::Flash, Wake::Other] {
            let mut boot = Boot {
                cause,
                verified: false,
                keys: Frame::default(),
            };
            let normal = matches!(cause, Wake::Flash | Wake::Other);
            assert_eq!(
                boot.start(false, false),
                if normal { Start::Splash } else { Start::Park }
            );
            assert_eq!(
                boot.start(true, false),
                match cause {
                    Wake::Power => Start::Retain,
                    Wake::Usb => Start::Park,
                    _ => Start::Splash,
                }
            );
            boot.verified = true;
            assert_eq!(
                boot.start(false, true),
                if cause == Wake::Usb {
                    Start::Park
                } else {
                    Start::Splash
                }
            );
            assert_eq!(
                boot.start(false, false) == Start::Retain,
                cause == Wake::Power
            );
        }
    }

    #[test]
    fn a_late_press_or_bounce_does_not_verify_a_wake() {
        let mut keys = Keys::default();
        let down = Sample {
            first: 4095,
            second: 1000,
            power: true,
        };
        let up = Sample {
            power: false,
            ..down
        };
        let mut v = Verify::new(23, true);
        assert_eq!(v.sample(&mut keys, down, 23), Check::SampleAgain);
        assert_eq!(v.sample(&mut keys, up, 32), Check::SampleAgain);
        assert_eq!(v.sample(&mut keys, down, 33), Check::SampleAgain);
        assert_eq!(v.sample(&mut keys, down, 39), Check::WaitForHold);
        assert_eq!(v.contact(true, 399), Check::WaitForHold);
        assert_eq!(v.contact(false, 400), Check::Done(false));
        assert_eq!(v.contact(true, 400), Check::Done(true));
        assert_eq!(v.finish(true).keys.down, 64 | 32);
        assert_eq!(
            Verify::new(500, false).contact(true, 511),
            Check::Done(false)
        );
    }

    #[test]
    fn divider_boundaries_and_missing_voltage() {
        assert_eq!(divider_percent(None), 0);
        assert_eq!(divider_percent(Some(0)), 0);
        for (i, mv) in [1783, 1855, 1878, 1890, 1903, 1923, 1948, 1975, 2010, 2065]
            .into_iter()
            .enumerate()
        {
            assert_eq!(divider_percent(Some(mv - 1)), i as u16 * 10);
            assert_eq!(divider_percent(Some(mv)), (i as u16 + 1) * 10);
        }
        assert_eq!(divider_percent(Some(u16::MAX)), 100);
    }
}
