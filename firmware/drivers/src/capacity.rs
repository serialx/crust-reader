//! X3 BQ27220 capacity correction. The app advances one step under its
//! render lock. The long gaps never own the I²C bus or add a timer task.
use crate::sensors::Sensors;
use embedded_hal_async::{delay::DelayNs, i2c::I2c};

const CELL: u16 = 650;
const DEFAULT: u16 = 3000;
const UPDATE: u16 = 1 << 10;
const LEARNED: u16 = 0x929d;
const DESIGN: u16 = 0x929f;
// TI Control() commands, in the order used by BatteryMonitor.
const ENTER: [u16; 5] = [0x0414, 0x3672, 0xffff, 0xffff, 0x0090];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Step {
    #[default]
    Check,
    Enter(usize),
    WaitForUpdate,
    Design,
    WaitForExit,
    Done,
}

#[derive(Default)]
pub struct Capacity {
    step: Step,
    at: u32,
    since: u32,
    update: bool,
    changed: bool,
}

fn too_high(mah: u16) -> bool {
    mah > CELL + CELL / 4
}

async fn write<I: I2c>(bus: &mut Sensors<I>, delay: &mut impl DelayNs, reg: u8, word: u16) -> bool {
    delay.delay_us(66).await;
    let [lo, hi] = word.to_le_bytes();
    bus.0.write(0x55, &[reg, lo, hi]).await.is_ok()
}

impl Capacity {
    fn next(&mut self, step: Step, now: u32, ms: u32) -> bool {
        self.step = step;
        self.at = now.wrapping_add(ms);
        true
    }

    async fn finish<I: I2c>(
        &mut self,
        bus: &mut Sensors<I>,
        delay: &mut impl DelayNs,
        now: u32,
    ) -> bool {
        if core::mem::take(&mut self.update) {
            let exit = if self.changed { 0x91 } else { 0x92 };
            if write(bus, delay, 0, exit).await {
                self.since = now;
                return self.next(Step::WaitForExit, now, 500);
            }
        }
        write(bus, delay, 0, 0x30).await;
        self.step = Step::Done;
        false
    }

    async fn replace<I: I2c>(
        &mut self,
        bus: &mut Sensors<I>,
        delay: &mut impl DelayNs,
        address: u16,
    ) -> bool {
        if !write(bus, delay, 0x3e, address).await {
            return false;
        }
        delay.delay_ms(10).await;
        let Some(raw) = bus.gauge(0x40).await else {
            return false;
        };
        let Some(sum) = bus.gauge(0x60).await else {
            return false;
        };
        let old = raw.swap_bytes();
        if (address == LEARNED && !too_high(old)) || (address == DESIGN && old != DEFAULT) {
            return true;
        }
        // The high byte is the block length. Reading the checksum also
        // advances the gauge's cursor, so reselect before the data write.
        self.changed = true;
        let [lo, hi] = sum.to_le_bytes();
        let [a, b] = old.to_be_bytes();
        let [c, d] = CELL.to_be_bytes();
        let check = lo
            .wrapping_add(a)
            .wrapping_add(b)
            .wrapping_sub(c)
            .wrapping_sub(d);
        if !write(bus, delay, 0x3e, address).await {
            return false;
        }
        delay.delay_ms(10).await;
        write(bus, delay, 0x40, CELL.swap_bytes()).await
            && write(bus, delay, 0x60, u16::from_le_bytes([check, hi])).await
    }

    /// Returns true only while another application poll is needed.
    pub async fn poll<I: I2c>(
        &mut self,
        bus: &mut Sensors<I>,
        delay: &mut impl DelayNs,
        now: u32,
    ) -> bool {
        if self.step == Step::Done {
            return false;
        }
        if self.step != Step::Check && (now.wrapping_sub(self.at) as i32) < 0 {
            return true;
        }
        if self.step == Step::Check {
            self.step = Step::Done;
            let Some(dc) = bus.gauge(0x3c).await else {
                return false;
            };
            let Some(status) = bus.gauge(0x3a).await else {
                return false;
            };
            self.update = status & UPDATE != 0;
            let security = (status >> 1) & 3;
            if dc == CELL {
                if self.update || security != 3 {
                    self.changed = true; // complete an interrupted update
                    return self.finish(bus, delay, now).await;
                }
                if !bus.gauge(0x12).await.is_some_and(too_high) {
                    return false;
                }
            } else if dc != DEFAULT {
                return false;
            }
            self.step = Step::Enter(match security {
                3 => 0,
                1 => 4,
                _ => 2,
            });
        }
        match self.step {
            Step::Enter(i) => {
                self.update |= i == 4;
                self.since = now;
                if write(bus, delay, 0, ENTER[i]).await {
                    return if i == 4 {
                        self.next(Step::WaitForUpdate, now, 500)
                    } else {
                        self.next(Step::Enter(i + 1), now, 1500)
                    };
                }
            }
            Step::WaitForUpdate | Step::WaitForExit => {
                let entering = self.step == Step::WaitForUpdate;
                let ready = bus
                    .gauge(0x3a)
                    .await
                    .is_some_and(|v| (v & UPDATE != 0) == entering);
                if !ready && now.wrapping_sub(self.since) < 5000 {
                    return self.next(self.step, now, 500);
                }
                if entering && ready && self.replace(bus, delay, LEARNED).await {
                    return self.next(Step::Design, now, 500);
                }
            }
            Step::Design => {
                self.replace(bus, delay, DESIGN).await;
            }
            Step::Check | Step::Done => return false,
        }
        self.finish(bus, delay, now).await
    }
}
