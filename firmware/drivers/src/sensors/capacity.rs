//! BQ27220 RAM profile. One step per available application frame. Long
//! settle times do not block the bus, painter, keys or application.
use super::Sensors;
use embedded_hal_async::{delay::DelayNs, i2c::I2c};

const LEARNED: u16 = 0x929d;
const DESIGN: u16 = 0x929f;
const ENTER: [u16; 5] = [0x0414, 0x3672, 0xffff, 0xffff, 0x0090];

#[derive(Default, Clone, Copy, PartialEq)]
enum Phase {
    #[default]
    Inspect,
    Enter(usize),
    WaitEntry,
    Design,
    WaitExit,
    Done,
}

#[derive(Default)]
pub struct Capacity {
    phase: Phase,
    due: u32,
    switched: u32,
    updating: bool,
    modified: bool,
}

impl<I: I2c> Sensors<I> {
    async fn word(&mut self, reg: u8, data: u16, delay: &mut impl DelayNs) -> bool {
        let [lo, hi] = data.to_le_bytes();
        let result = self.0.write(0x55, &[reg, lo, hi]).await;
        delay.delay_us(66).await;
        result.is_ok()
    }
}

impl Capacity {
    fn schedule(&mut self, phase: Phase, now: u32, gap: u32) -> bool {
        self.phase = phase;
        self.due = now.wrapping_add(gap);
        true
    }

    /// Select again after reading the checksum. The gauge auto-advances
    /// to the next block. Parameter words are big endian, commands LE.
    async fn replace(
        &mut self,
        s: &mut Sensors<impl I2c>,
        d: &mut impl DelayNs,
        addr: u16,
        mah: u16,
    ) -> bool {
        if !s.word(0x3e, addr, d).await {
            return false;
        }
        d.delay_ms(10).await;
        let Some(old) = s.gauge(0x40).await else {
            return false;
        };
        let Some(sum) = s.gauge(0x60).await else {
            return false;
        };
        let value = old.swap_bytes();
        if (addr == DESIGN && value != 3000) || (addr == LEARNED && !too_high(value, mah)) {
            return true;
        }
        self.modified = true;
        let delta = |n: u16| (n as u8).wrapping_add((n >> 8) as u8);
        let check = (sum as u8)
            .wrapping_add(delta(old))
            .wrapping_sub(delta(mah));
        if !s.word(0x3e, addr, d).await {
            return false;
        }
        d.delay_ms(10).await;
        s.word(0x40, mah.swap_bytes(), d).await
            && s.word(0x60, sum & 0xff00 | u16::from(check), d).await
    }

    pub async fn step(
        &mut self,
        s: &mut Sensors<impl I2c>,
        d: &mut impl DelayNs,
        now: u32,
        mah: u16,
    ) -> bool {
        if self.phase == Phase::Done || mah == 0 {
            return false;
        }
        if self.phase != Phase::Inspect && (now.wrapping_sub(self.due) as i32) < 0 {
            return true;
        }
        if self.phase == Phase::Inspect {
            self.phase = Phase::Done;
            let Some(design) = s.gauge(0x3c).await else {
                return false;
            };
            let Some(status) = s.gauge(0x3a).await else {
                return false;
            };
            self.updating = status & 0x0400 != 0;
            let level = (status >> 1) & 3;
            if design == mah && (self.updating || level != 3) {
                // A prior start was interrupted before closing the gauge.
                self.modified = true;
            } else {
                if design == mah {
                    if !s.gauge(0x12).await.is_some_and(|v| too_high(v, mah)) {
                        return false;
                    }
                } else if design != 3000 {
                    return false;
                }
                self.phase = Phase::Enter(match level {
                    3 => 0,
                    1 => 4,
                    _ => 2,
                });
            }
        }
        match self.phase {
            Phase::Enter(i) => {
                let last = i + 1 == ENTER.len();
                self.updating |= last;
                self.switched = now;
                if s.word(0, ENTER[i], d).await {
                    return if last {
                        self.schedule(Phase::WaitEntry, now, 500)
                    } else {
                        self.schedule(Phase::Enter(i + 1), now, 1500)
                    };
                }
            }
            Phase::WaitEntry | Phase::WaitExit => {
                let enter = self.phase == Phase::WaitEntry;
                let reached = s
                    .gauge(0x3a)
                    .await
                    .is_some_and(|v| (v & 0x0400 != 0) == enter);
                if !reached && now.wrapping_sub(self.switched) < 5000 {
                    return self.schedule(self.phase, now, 500);
                }
                if reached && enter && self.replace(s, d, LEARNED, mah).await {
                    return self.schedule(Phase::Design, now, 500);
                }
            }
            Phase::Design => {
                self.replace(s, d, DESIGN, mah).await;
            }
            Phase::Done | Phase::Inspect => {}
        }
        if self.updating {
            self.updating = false;
            self.switched = now;
            if s.word(0, if self.modified { 0x91 } else { 0x92 }, d).await {
                return self.schedule(Phase::WaitExit, now, 500);
            }
        }
        s.word(0, 0x30, d).await;
        self.phase = Phase::Done;
        false
    }
}

fn too_high(learned: u16, mah: u16) -> bool {
    learned > mah.saturating_add(mah / 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use embassy_futures::block_on;
    use embedded_hal_async::i2c::{ErrorKind, ErrorType, Operation};

    struct Time;
    impl DelayNs for Time {
        async fn delay_ns(&mut self, _: u32) {}
    }
    struct Gauge {
        design: u16,
        learned: u16,
        status: u16,
        writes: Vec<(u8, u16)>,
        fail_block: bool,
    }
    impl ErrorType for Gauge {
        type Error = ErrorKind;
    }
    impl I2c for Gauge {
        async fn transaction(
            &mut self,
            addr: u8,
            t: &mut [Operation<'_>],
        ) -> Result<(), Self::Error> {
            assert_eq!(addr, 0x55);
            match t {
                [Operation::Write([reg]), Operation::Read(bytes)] => {
                    let value = match reg {
                        0x3c => self.design,
                        0x3a => self.status,
                        0x12 => self.learned,
                        0x40 => 3000u16.swap_bytes(),
                        0x60 => 0x243f,
                        _ => panic!(),
                    };
                    bytes.copy_from_slice(&value.to_le_bytes());
                }
                [Operation::Write([reg, lo, hi])] => {
                    let value = u16::from_le_bytes([*lo, *hi]);
                    self.writes.push((*reg, value));
                    match (*reg, value) {
                        (0, 0x90) => self.status |= 0x400,
                        (0, 0x91 | 0x92) => self.status &= !0x400,
                        (0x3e, _) if self.fail_block => return Err(ErrorKind::Other),
                        _ => {}
                    }
                }
                _ => panic!(),
            }
            Ok(())
        }
    }
    fn run(design: u16, learned: u16, status: u16, fail_block: bool) -> Vec<(u8, u16)> {
        let mut c = Capacity::default();
        let mut gauge = Sensors(Gauge {
            design,
            learned,
            status,
            writes: Vec::new(),
            fail_block,
        });
        for tick in 0..150 {
            if !block_on(c.step(
                &mut gauge,
                &mut Time,
                (u32::MAX - 750).wrapping_add(tick * 100),
                650,
            )) {
                return gauge.0.writes;
            }
        }
        panic!("profile did not finish")
    }
    #[test]
    fn leave_valid_and_custom_profiles_alone() {
        assert!(run(650, 812, 6, false).is_empty());
        assert!(run(890, 3000, 6, false).is_empty());
        assert_eq!(run(650, 650, 0x400, false), [(0, 0x91), (0, 0x30)]);
    }
    #[test]
    fn default_profile_checksum_and_failed_select_recovery() {
        let writes = run(3000, 3000, 6, false);
        assert_eq!(
            &writes[5..10],
            &[
                (0x3e, LEARNED),
                (0x3e, LEARNED),
                (0x40, 650u16.swap_bytes()),
                (0x60, 0x2476),
                (0x3e, DESIGN)
            ]
        );
        assert!(writes.ends_with(&[(0, 0x91), (0, 0x30)]));
        let failed = run(650, 813, 6, true);
        assert!(failed.ends_with(&[(0x3e, LEARNED), (0, 0x92), (0, 0x30)]));
        assert!(!failed.contains(&(0x3e, DESIGN)));
    }
}
