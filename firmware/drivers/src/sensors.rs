//! X3 two-pass board detection and physical register formats.
use embedded_hal_async::i2c::I2c;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    X3,
    X4,
}

pub fn identify(a: u8, b: u8) -> Option<Board> {
    match (a, b) {
        (2.., 2..) => Some(Board::X3),
        (0, 0) => Some(Board::X4),
        _ => None,
    }
}

pub struct Sensors<I>(pub I);

impl<I: I2c> Sensors<I> {
    async fn read<const N: usize>(&mut self, chip: u8, register: u8) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        self.0
            .write_read(chip, &[register], &mut bytes)
            .await
            .ok()?;
        Some(bytes)
    }
    pub async fn gauge(&mut self, reg: u8) -> Option<u16> {
        Some(u16::from_le_bytes(self.read(0x55, reg).await?))
    }
    pub async fn percent(&mut self) -> Option<u16> {
        self.gauge(0x2c).await.map(|soc| soc.min(100))
    }
    pub async fn charging(&mut self) -> bool {
        self.gauge(0x0c).await.is_some_and(|ma| ma as i16 > 0)
    }
    pub async fn standby(&mut self) -> bool {
        let Some(addr) = self.imu_address().await else {
            return false;
        };
        // Try the oscillator even when stopping the sensor engines failed.
        let engines = self.0.write(addr, &[8, 0]).await;
        let oscillator = self.0.write(addr, &[2, 0x41]).await;
        engines.is_ok() && oscillator.is_ok()
    }
    pub async fn probe(&mut self) -> u8 {
        let gauge = matches!(self.gauge(0x2c).await, Some(0..=100))
            && matches!(self.gauge(8).await, Some(2500..=5000));
        let clock = self
            .read::<1>(0x68, 0)
            .await
            .is_some_and(|[v]| bcd(v & 0x7f).is_some_and(|s| s < 60));
        let tilt = self.imu_address().await.is_some();
        u8::from(gauge) + u8::from(clock) + u8::from(tilt)
    }
    pub async fn imu_address(&mut self) -> Option<u8> {
        for addr in [0x6b, 0x6a] {
            if self.read(addr, 0).await == Some([5]) {
                return Some(addr);
            }
        }
        None
    }
    pub async fn start_clock(&mut self) -> bool {
        self.read::<1>(0x68, 15).await.is_some() && self.0.write(0x68, &[14, 4]).await.is_ok()
    }
    pub async fn calendar(&mut self) -> Option<Calendar> {
        if self.read::<1>(0x68, 15).await?[0] & 128 != 0 {
            return None;
        }
        Calendar::decode(self.read(0x68, 0).await?)
    }
}

fn bcd(v: u8) -> Option<u8> {
    (v & 15 <= 9 && v >> 4 <= 9).then(|| (v >> 4) * 10 + (v & 15))
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct Calendar {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}
impl Calendar {
    pub fn decode(bytes: [u8; 7]) -> Option<Self> {
        let [ss, mm, hh, _, dd, mon, yy] = bytes;
        let hour = if hh & 64 == 0 {
            bcd(hh & 63)?
        } else {
            let h = bcd(hh & 31)?;
            if !(1..=12).contains(&h) {
                return None;
            }
            h % 12 + if hh & 32 != 0 { 12 } else { 0 }
        };
        let date = Self {
            year: 2000 + u16::from(bcd(yy)?),
            month: bcd(mon & 31)?,
            day: bcd(dd & 63)?,
            hour,
            minute: bcd(mm & 127)?,
            second: bcd(ss & 127)?,
        };
        ((1..=12).contains(&date.month)
            && (1..=31).contains(&date.day)
            && hour < 24
            && date.minute < 60
            && date.second < 60)
            .then_some(date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_two_independent_passes() {
        assert_eq!(identify(0, 0), Some(Board::X4));
        assert_eq!(identify(2, 3), Some(Board::X3));
        assert_eq!(identify(3, 1), None);
        assert_eq!(identify(0, 1), None);
    }
    #[test]
    fn reject_bad_bcd_and_convert_am_pm() {
        let read = |hour| Calendar::decode([0x58, 0x12, hour, 5, 0x31, 0x12, 0x26]).map(|t| t.hour);
        assert_eq!(read(0x52), Some(0));
        assert_eq!(read(0x72), Some(12));
        assert_eq!(read(0x23), Some(23));
        assert_eq!(read(0x24), None);
        assert_eq!(read(0x1a), None);
    }
}
