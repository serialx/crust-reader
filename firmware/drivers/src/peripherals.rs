//! Register transactions for the preview boards. The caller owns the wire.
//! All I/O, including polling delays, is asynchronous. A missing part never
//! turns into a successful read of zero.
use crate::sensors::Calendar;
use embedded_hal_async::{delay::DelayNs, i2c::I2c};

pub mod light;
pub mod supply;
pub mod touch;

pub struct Bus<'a, I>(pub &'a mut I);
impl<I: I2c> Bus<'_, I> {
    pub async fn read<const N: usize>(&mut self, addr: u8, reg: u8) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        self.0.write_read(addr, &[reg], &mut bytes).await.ok()?;
        Some(bytes)
    }
    pub async fn byte(&mut self, addr: u8, reg: u8) -> Option<u8> {
        Some(self.read::<1>(addr, reg).await?[0])
    }
    pub async fn write(&mut self, addr: u8, bytes: &[u8]) -> Option<()> {
        self.0.write(addr, bytes).await.ok()
    }
    pub async fn program(&mut self, addr: u8, regs: &[[u8; 2]]) -> Option<()> {
        for pair in regs {
            self.write(addr, pair).await?;
        }
        Some(())
    }
    pub async fn modify(&mut self, addr: u8, reg: u8, mask: u8, value: u8) -> Option<()> {
        let old = self.byte(addr, reg).await?;
        self.write(addr, &[reg, (old & !mask) | (value & mask)])
            .await
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Pcf8563,
    Pcf85063,
    Rx8130,
}
impl Clock {
    pub fn from_board(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::Pcf8563),
            3 => Some(Self::Rx8130),
            4 => Some(Self::Pcf85063),
            _ => None,
        }
    }
    // Rtc.cpp:104-144. A preceding probe can leave the wire unavailable.
    pub async fn begin(
        self,
        bus: &mut Bus<'_, impl I2c>,
        addr: u8,
        delay: &mut impl DelayNs,
    ) -> Option<()> {
        for _ in 0..3 {
            if bus
                .byte(addr, if self == Self::Rx8130 { 0x1e } else { 0 })
                .await
                .is_some()
            {
                if self == Self::Pcf8563 {
                    bus.write(addr, &[0x0d, 0]).await?;
                }
                return Some(());
            }
            delay.delay_ms(10).await;
        }
        None
    }
    // Rtc.cpp:220-284. Even a failed block write must restart RX8130.
    pub async fn set(
        self,
        bus: &mut Bus<'_, impl I2c>,
        addr: u8,
        mut time: Calendar,
        weekday: u8,
    ) -> Option<()> {
        let century = self == Self::Pcf8563 && time.year < 2000;
        if century {
            time.year += 100;
        }
        let mut data = time.registers(weekday)?;
        if self == Self::Rx8130 {
            data[0] = 0x10;
            data[4] = 1 << weekday;
            let control = bus.byte(addr, 0x1e).await?;
            bus.write(addr, &[0x1e, control | 0x40]).await?;
            let written = bus.write(addr, &data).await;
            bus.write(addr, &[0x1e, control & !0x40]).await?;
            written?;
            return bus.write(addr, &[0x1d, 0xbd]).await;
        }
        data[0] = if self == Self::Pcf8563 { 2 } else { 4 };
        data[4] = data[5];
        data[5] = weekday;
        if century {
            data[6] |= 0x80;
        }
        bus.write(addr, &data).await
    }
    // Rtc.cpp:145-218. The PCF chips place the weekday after the day.
    pub async fn now(self, bus: &mut Bus<'_, impl I2c>, addr: u8) -> Option<Calendar> {
        let reg = match self {
            Self::Pcf8563 => 2,
            Self::Pcf85063 => 4,
            Self::Rx8130 => {
                if bus.byte(addr, 0x1d).await? & 2 != 0 {
                    return None;
                }
                0x10
            }
        };
        let mut data = bus.read::<7>(addr, reg).await?;
        if self != Self::Rx8130 {
            if data[0] & 0x80 != 0 {
                return None;
            }
            data.swap(3, 4);
        }
        data[2] &= 63;
        let mut time = Calendar::decode(data)?;
        if self == Self::Pcf8563 && data[5] & 0x80 != 0 {
            time.year -= 100;
        }
        Some(time)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Lsm6ds3,
    Qmi8658,
    Sc7a20,
    Bmi270,
}
pub struct Motion {
    pub chip: Chip,
    pub addr: u8,
    configured: bool,
}
impl Motion {
    // Imu.cpp:185-219,287-375. Probe the strapped alternate address too.
    pub async fn begin(
        bus: &mut Bus<'_, impl I2c>,
        delay: &mut impl DelayNs,
        id: u8,
        preferred: u8,
    ) -> Option<Self> {
        let (chip, reg, expected) = match id {
            1 => (Chip::Lsm6ds3, 0xf, 0x6a),
            2 => (Chip::Qmi8658, 0, 5),
            3 => (Chip::Sc7a20, 0xf, 0x11),
            4 => (Chip::Bmi270, 0, 0x24),
            _ => return None,
        };
        let mut found = None;
        for a in [preferred, preferred ^ 1] {
            if bus.byte(a, reg).await == Some(expected)
                && (chip != Chip::Sc7a20 || bus.byte(a, 0x70).await == Some(0x28))
            {
                found = Some(a);
                break;
            }
            if chip == Chip::Lsm6ds3 {
                break;
            }
        }
        let addr = found?;
        let mut sensor = Self {
            chip,
            addr,
            configured: true,
        };
        match chip {
            Chip::Lsm6ds3 => {
                bus.program(addr, &[[0x12, 0x44], [0x10, 0x40], [0x11, 0x40]])
                    .await?
            }
            Chip::Qmi8658 => {
                if bus
                    .program(addr, &[[8, 0], [2, 0x40], [3, 6], [4, 0x56], [8, 3]])
                    .await
                    .is_none()
                {
                    sensor.sleep(bus).await;
                    return None;
                }
            }
            Chip::Sc7a20 => {
                bus.program(
                    addr,
                    &[
                        [0x20, 7],
                        [0x1f, 1],
                        [0x21, 0],
                        [0x22, 0],
                        [0x23, 0x80],
                        [0x24, 0],
                        [0x25, 0],
                        [0x2e, 0],
                    ],
                )
                .await?;
                if addr == 0x18 {
                    bus.modify(addr, 0x57, 8, 8).await?;
                }
                sensor.wake(bus, delay).await?;
            }
            Chip::Bmi270 => {
                sensor.configured = false;
                if bus.byte(addr, 0x21).await.is_some_and(|v| v & 15 == 1) {
                    sensor.start_bmi(bus, delay, &[]).await?;
                }
            }
        }
        Some(sensor)
    }
    // Imu.cpp:226-270. Download Bosch's config once per power cycle.
    async fn start_bmi(
        &mut self,
        bus: &mut Bus<'_, impl I2c>,
        delay: &mut impl DelayNs,
        blob: &[u8],
    ) -> Option<()> {
        let a = self.addr;
        if bus.byte(a, 0x21).await? & 15 != 1 {
            if blob.len() != 8192 {
                return None;
            }
            bus.write(a, &[0x7e, 0xb6]).await;
            delay.delay_ms(10).await;
            bus.write(a, &[0x7c, 0]).await?;
            delay.delay_us(500).await;
            bus.write(a, &[0x59, 0]).await?;
            let mut packet = [0x5e; 65];
            for (n, part) in blob.as_chunks::<64>().0.iter().enumerate() {
                bus.write(a, &[0x5b, 0, (n * 2) as u8]).await?;
                packet[1..].copy_from_slice(part);
                bus.write(a, &packet).await?;
            }
            bus.write(a, &[0x59, 1]).await?;
            let mut ready = false;
            for _ in 0..15 {
                delay.delay_ms(10).await;
                if bus.byte(a, 0x21).await.is_some_and(|v| v & 15 == 1) {
                    ready = true;
                    break;
                }
            }
            if !ready {
                return None;
            }
        }
        bus.write(a, &[0x7c, 0]).await?;
        delay.delay_us(500).await;
        bus.program(
            a,
            &[[0x40, 0xa8], [0x41, 0], [0x42, 0xa8], [0x43, 2], [0x7d, 6]],
        )
        .await?;
        self.configured = true;
        Some(())
    }
    pub async fn sleep(&self, bus: &mut Bus<'_, impl I2c>) -> Option<()> {
        let regs: &[[u8; 2]] = match self.chip {
            Chip::Lsm6ds3 => &[[0x10, 0], [0x11, 0]],
            Chip::Qmi8658 => {
                let engines = bus.write(self.addr, &[8, 0]).await;
                return engines.and(bus.write(self.addr, &[2, 0x41]).await);
            }
            Chip::Sc7a20 => &[[0x20, 7]],
            Chip::Bmi270 if self.configured => &[[0x7d, 0], [0x7c, 1]],
            Chip::Bmi270 => &[],
        };
        bus.program(self.addr, regs).await
    }
    pub async fn wake(&self, bus: &mut Bus<'_, impl I2c>, delay: &mut impl DelayNs) -> Option<()> {
        let a = self.addr;
        match self.chip {
            Chip::Lsm6ds3 => bus.program(a, &[[0x10, 0x40], [0x11, 0x40]]).await?,
            Chip::Qmi8658 => bus.program(a, &[[2, 0x40], [8, 3]]).await?,
            Chip::Sc7a20 => {
                bus.write(a, &[0x20, 0x57]).await?;
                delay.delay_ms(10).await;
            }
            Chip::Bmi270 if self.configured => {
                bus.write(a, &[0x7c, 0]).await?;
                delay.delay_us(500).await;
                bus.write(a, &[0x7d, 6]).await?;
            }
            Chip::Bmi270 => {}
        }
        Some(())
    }
    // Imu.cpp:383-465. HalTiltSensor consumes gx and gy. Read the full sample.
    pub async fn tilt(
        &mut self,
        bus: &mut Bus<'_, impl I2c>,
        delay: &mut impl DelayNs,
        blob: &[u8],
        axes: [bool; 3],
    ) -> Option<[f32; 2]> {
        let a = self.addr;
        let data: [u8; 6] = match self.chip {
            Chip::Lsm6ds3 => {
                let g = bus.read(a, 0x22).await?;
                bus.read::<6>(a, 0x28).await?;
                g
            }
            Chip::Qmi8658 => {
                let g = bus.read(a, 0x3b).await?;
                bus.read::<6>(a, 0x35).await?;
                g
            }
            Chip::Sc7a20 => {
                if bus.byte(a, 0x27).await? & 8 == 0 {
                    return None;
                }
                bus.read::<6>(a, 0xa8).await?;
                return Some([0.0; 2]);
            }
            Chip::Bmi270 => {
                if !self.configured {
                    self.start_bmi(bus, delay, blob).await?;
                }
                bus.read::<12>(a, 0x0c).await?[6..].try_into().ok()?
            }
        };
        let scale = match self.chip {
            Chip::Lsm6ds3 => 8.75 / 1000.0,
            Chip::Bmi270 => 500.0 / 32768.0,
            _ => 1.0 / 64.0,
        };
        let mut xy = [0.0; 2];
        for (dst, raw) in xy.iter_mut().zip(data.as_chunks::<2>().0) {
            *dst = f32::from(i16::from_le_bytes(*raw)) * scale;
        }
        if axes[0] {
            xy.swap(0, 1);
        }
        if axes[1] {
            xy[0] = -xy[0];
        }
        if axes[2] {
            xy[1] = -xy[1];
        }
        Some(xy)
    }
}
