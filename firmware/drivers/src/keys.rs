//! Xteink ADC ladders. Edges last exactly one application frame.
#[derive(Default, Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sample {
    pub first: u16,
    pub second: u16,
    pub power: bool,
}

impl Sample {
    pub fn buttons(self) -> u8 {
        let front = match self.first {
            ..=750 => 8,
            751..=2090 => 4,
            2091..=3100 => 2,
            3101..=3900 => 1,
            _ => 0,
        };
        let side = match self.second {
            ..=1120 => 32,
            1121..=3900 => 16,
            _ => 0,
        };
        front | side | (u8::from(self.power) << 6)
    }
}

#[derive(Default)]
pub struct Keys {
    candidate: u8,
    changed: u32,
    down: u8,
    start: [u32; 2],
    finish: [u32; 2],
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Frame {
    pub down: u8,
    pub pressed: u8,
    pub released: u8,
    pub held_ms: u32,
    pub power_ms: u32,
}

impl Keys {
    pub fn pending(&self) -> bool {
        self.down != self.candidate
    }

    pub fn sample(&mut self, raw: Sample, now: u32) -> Frame {
        self.buttons(raw.buttons(), now)
    }

    pub fn buttons(&mut self, buttons: u8, now: u32) -> Frame {
        if buttons != self.candidate {
            self.changed = now;
            self.candidate = buttons;
        }
        let next = if now.wrapping_sub(self.changed) > 5 {
            buttons
        } else {
            self.down
        };
        self.apply(next, now)
    }

    fn apply(&mut self, next: u8, now: u32) -> Frame {
        let before = self.down;
        self.down = next;
        let mut held = [0; 2];
        for (i, mask) in [u8::MAX, 64].into_iter().enumerate() {
            match (before & mask != 0, self.down & mask != 0) {
                (false, true) => self.start[i] = now,
                (true, false) => self.finish[i] = now,
                _ => {}
            }
            let end = if self.down & mask == 0 {
                self.finish[i]
            } else {
                now
            };
            held[i] = end.wrapping_sub(self.start[i]);
        }
        Frame {
            down: self.down,
            pressed: self.down & !before,
            released: before & !self.down,
            held_ms: held[0],
            power_ms: held[1],
        }
    }
}

/// Sticky and Paper Mono use release clicks and timed holds, with no
/// debounce in these two modes (InputManager.cpp:535-643,654-683).
#[derive(Default)]
pub struct Digital {
    keys: Keys,
    physical: u8,
    since: u32,
    long: bool,
    chord: bool,
}

impl Digital {
    pub fn buttons(&mut self, raw: u8, now: u32, style: u8, short_power: bool) -> Frame {
        let (mask, threshold) = match style {
            3 => (64, 400),
            5 => (48, 650),
            _ => return self.keys.buttons(raw, now),
        };
        let physical = raw & mask;
        let mut next = raw & !mask;
        let mut click = 0;
        let elapsed = now.wrapping_sub(self.since);
        if physical != self.physical {
            if physical == 0 && !self.long && !self.chord {
                click = match self.physical {
                    64 if !short_power => 2,
                    16 | 32 => self.physical,
                    _ => 0,
                };
            }
            self.chord = physical == 48 || self.chord && physical != 0;
            self.physical = physical;
            self.since = now;
            self.long = false;
        }
        let ms = now.wrapping_sub(self.since);
        if physical == 64 && short_power {
            next |= 64;
        } else if physical != 0 && ms >= threshold {
            self.long = true;
            next |= match physical {
                16 => 1,
                32 => 2,
                _ => 64,
            };
        }
        let mut f = self.keys.apply(next, now);
        if physical != 0 && next & 64 != 0 && matches!(physical, 48 | 64) {
            self.keys.start[1] = self.since;
            f.power_ms = ms;
        }
        if click != 0 {
            f.pressed |= click;
            f.released |= click;
            f.held_ms = elapsed;
        }
        f
    }
}

/// Time edges at the ADC, before the guest can block on rendering or storage.
/// Keep at most four full taps. On overflow reconcile the physical state
/// against the last observed one, so no key stays logically held.
pub struct Inbox {
    events: [Frame; 8],
    count: usize,
    last: u8,
    current: Frame,
    raw: Sample,
}
impl Default for Inbox {
    fn default() -> Self {
        Self {
            raw: Sample {
                first: 4095,
                second: 4095,
                power: false,
            },
            events: [Frame::default(); 8],
            count: 0,
            last: 0,
            current: Frame::default(),
        }
    }
}
impl Inbox {
    pub fn push(&mut self, raw: Sample, frame: Frame) {
        self.raw = raw;
        self.current = Frame {
            pressed: 0,
            released: 0,
            ..frame
        };
        if frame.pressed | frame.released == 0 {
            return;
        }
        if self.count == self.events.len() {
            self.count = 0;
            self.events[0] = Frame {
                pressed: frame.down & !self.last,
                released: self.last & !frame.down,
                ..frame
            };
        } else {
            self.events[self.count] = frame;
        }
        self.count += 1;
    }
    pub fn take(&mut self) -> Frame {
        let frame = if self.count > 0 {
            let first = self.events[0];
            self.events.copy_within(1..self.count, 0);
            self.count -= 1;
            first
        } else {
            self.current
        };
        self.last = frame.down;
        frame
    }
    pub fn raw(&self) -> Sample {
        self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_render_does_not_turn_two_taps_into_a_hold() {
        let mut queue = Inbox::default();
        let mut keys = Keys::default();
        let idle = queue.raw();
        for t in (0..1300).step_by(10) {
            let raw = if (0..150).contains(&t) || (500..650).contains(&t) {
                Sample { first: 700, ..idle }
            } else {
                idle
            };
            queue.push(raw, keys.sample(raw, t));
        }
        assert_eq!(queue.raw(), idle);
        for _ in 0..2 {
            assert_eq!(queue.take().pressed, 8);
            let release = queue.take();
            assert_eq!((release.released, release.held_ms), (8, 150));
        }
        assert_eq!(queue.take().released, 0);
        for i in 0..12 {
            let down = i % 2 == 0;
            queue.push(
                idle,
                Frame {
                    down: u8::from(down),
                    pressed: u8::from(down),
                    released: u8::from(!down),
                    ..Frame::default()
                },
            );
        }
        for _ in 0..8 {
            queue.take();
        }
        assert_eq!(queue.take().down, 0);
    }
    #[test]
    fn contacts() {
        for (first, expected) in [
            (0, 8),
            (750, 8),
            (751, 4),
            (2090, 4),
            (2091, 2),
            (3100, 2),
            (3101, 1),
            (3900, 1),
            (3901, 0),
            (4095, 0),
        ] {
            for (second, side) in [(1120, 32), (1121, 16), (3900, 16), (3901, 0)] {
                assert_eq!(
                    Sample {
                        first,
                        second,
                        power: false
                    }
                    .buttons(),
                    expected | side
                );
            }
        }
    }
    #[test]
    fn reject_bounce_and_preserve_release_duration_across_wrap() {
        let mut keys = Keys::default();
        let idle = Sample {
            first: 4095,
            second: 4095,
            power: false,
        };
        let key = Sample {
            power: true,
            ..idle
        };
        keys.sample(key, u32::MAX - 8);
        assert_eq!(keys.sample(idle, u32::MAX - 4).pressed, 0);
        keys.sample(key, u32::MAX - 2);
        assert_eq!(keys.sample(key, 2).pressed, 0);
        assert_eq!(keys.sample(key, 3).pressed, 64);
        assert_eq!(keys.sample(key, 4).pressed, 0);
        keys.sample(idle, 10);
        let released = keys.sample(idle, 16);
        assert_eq!((released.released, released.power_ms), (64, 13));
        assert_eq!(keys.sample(idle, 20).released, 0);
    }
}

/// Calibrated mV on GPIO4, SDK InputManager.cpp:62-71, 219-236.
/// No key lies in a gap between windows, including a missing ADC reading.
pub fn onepage(mv: Option<u16>) -> u8 {
    match mv {
        Some(2400..=2800) => 1,
        Some(1780..=2140) => 4,
        Some(1140..=1500) => 8,
        Some(0..=250) => 2,
        _ => 0,
    }
}

#[test]
fn onepage_ladder_rejects_gaps_and_failed_reads() {
    for (lo, hi, button) in [
        (0u16, 250, 2),
        (1140, 1500, 8),
        (1780, 2140, 4),
        (2400, 2800, 1),
    ] {
        assert_eq!(onepage(Some(lo)), button);
        assert_eq!(onepage(Some(hi)), button);
        assert_eq!(onepage(lo.checked_sub(1)), 0);
        assert_eq!(onepage(Some(hi + 1)), 0);
    }
    assert_eq!(onepage(None), 0);
}

#[test]
fn shared_click_hold_and_chord_have_no_extra_release() {
    let mut d = Digital::default();
    let mut press = |raw, t| d.buttons(raw, t, 3, false);
    assert_eq!(press(64, 10).pressed, 0);
    assert_eq!(press(64, 409).pressed, 0);
    let click = press(0, 410);
    assert_eq!((click.pressed, click.released, click.held_ms), (2, 2, 400));
    press(64, 520);
    let held = press(64, 920);
    assert_eq!((held.pressed, held.power_ms), (64, 400));
    assert_eq!(press(0, 925).released, 64);
    assert_eq!(d.buttons(64, 930, 3, true).pressed, 64);
    assert_eq!(d.buttons(0, 950, 3, true).pressed, 0);

    let mut d = Digital::default();
    for (physical, long) in [(16, 1), (32, 2), (48, 64)] {
        let mut press = |raw, t| d.buttons(raw, t, 5, false);
        press(physical, 1);
        let click = press(0, 100);
        let short = if physical == 48 { 0 } else { physical };
        assert_eq!((click.pressed, click.released), (short, short));
        press(physical, 500);
        assert_eq!(press(physical, 1149).down, 0);
        assert_eq!(press(physical, 1150).pressed, long);
        if physical == 48 {
            press(32, 1160);
        }
        assert_eq!(press(0, 1190).pressed, 0);
    }
}
