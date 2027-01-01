//! X3 two-pass board detection and physical register formats.
use embedded_hal_async::i2c::I2c;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    X3,
    X4,
}

impl Board {
    pub fn code(self) -> u8 {
        match self {
            Self::X4 => 1,
            Self::X3 => 2,
        }
    }

    /// cphw/dev_ovr and dev_det use the same codes. Invalid values mean automatic.
    pub fn stored(forced: Option<u8>, cached: impl FnOnce() -> Option<u8>) -> Option<Self> {
        let decode = |value| match value {
            1 => Some(Self::X4),
            2 => Some(Self::X3),
            _ => None,
        };
        forced
            .and_then(decode)
            .or_else(|| cached().and_then(decode))
    }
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
    // QMI8658, CTRL1 auto-increment, CTRL2 ±2g and CTRL3 ±512 dps,
    // both at 117 Hz. Put the oscillator back in standby on a partial init.
    pub async fn begin_imu(&mut self) -> Option<u8> {
        let addr = self.imu_address().await?;
        for pair in [[8, 0], [2, 0x40], [3, 6], [4, 0x56], [8, 3]] {
            if self.0.write(addr, &pair).await.is_err() {
                self.sleep_imu(addr).await;
                return None;
            }
        }
        Some(addr)
    }
    pub async fn sleep_imu(&mut self, addr: u8) -> bool {
        let disabled = self.0.write(addr, &[8, 0]).await.is_ok();
        self.0.write(addr, &[2, 0x41]).await.is_ok() && disabled
    }
    pub async fn wake_imu(&mut self, addr: u8) -> bool {
        self.0.write(addr, &[2, 0x40]).await.is_ok() && self.0.write(addr, &[8, 3]).await.is_ok()
    }
    pub async fn rotation(&mut self, addr: u8) -> Option<[f32; 2]> {
        let [a, b, c, d, _, _] = self.read(addr, 0x3b).await?;
        self.read::<6>(addr, 0x35).await?;
        Some([[a, b], [c, d]].map(|v| f32::from(i16::from_le_bytes(v)) / 64.0))
    }
    pub async fn start_clock(&mut self) -> bool {
        self.read::<1>(0x68, 15).await.is_some() && self.0.write(0x68, &[14, 4]).await.is_ok()
    }
    pub async fn set_calendar(&mut self, date: Calendar, weekday: u8) -> bool {
        let Some(data) = date.registers(weekday) else {
            return false;
        };
        if self.0.write(0x68, &data).await.is_err() {
            return false;
        }
        if let Some([status]) = self.read::<1>(0x68, 15).await {
            let _ = self.0.write(0x68, &[15, status & !128]).await;
        }
        true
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
    pub(crate) fn registers(self, weekday: u8) -> Option<[u8; 8]> {
        if self.second >= 60
            || self.minute >= 60
            || self.hour >= 24
            || self.day > 31
            || self.month > 12
            || weekday > 6
            || !(2000..2100).contains(&self.year)
        {
            return None;
        }
        let bcd = |v: u8| (v / 10) * 16 + v % 10;
        let data = [
            0,
            bcd(self.second),
            bcd(self.minute),
            bcd(self.hour),
            if weekday == 0 { 7 } else { weekday },
            bcd(self.day),
            bcd(self.month),
            bcd((self.year % 100) as u8),
        ];
        (Self::decode(data[1..].try_into().ok()?) == Some(self)).then_some(data)
    }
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
    fn qmi_second_address_and_partial_setup_failure() {
        use embedded_hal_async::i2c::{ErrorKind, ErrorType, Operation};
        struct Chip {
            ctrl1: u8,
            fail: bool,
        }
        impl ErrorType for Chip {
            type Error = ErrorKind;
        }
        impl I2c for Chip {
            async fn transaction(
                &mut self,
                address: u8,
                transactions: &mut [Operation<'_>],
            ) -> Result<(), Self::Error> {
                if address != 0x6a {
                    return Err(ErrorKind::Other);
                }
                match transactions {
                    [Operation::Write([2, value])] => self.ctrl1 = *value,
                    [Operation::Write([4, _])] if self.fail => return Err(ErrorKind::Other),
                    [Operation::Write([_, _])] => (),
                    [Operation::Write([0]), Operation::Read(buf)] => buf[0] = 5,
                    [Operation::Write([0x3b]), Operation::Read(buf)] => {
                        buf.copy_from_slice(&[64, 0, 128, 255, 0, 0])
                    }
                    [Operation::Write([0x35]), Operation::Read(buf)] => buf.fill(0),
                    _ => return Err(ErrorKind::Other),
                }
                Ok(())
            }
        }
        embassy_futures::block_on(async {
            let mut sensor = Sensors(Chip {
                ctrl1: 0,
                fail: false,
            });
            assert_eq!(sensor.begin_imu().await, Some(0x6a));
            assert_eq!(sensor.rotation(0x6a).await, Some([1., -2.]));
            assert!(sensor.sleep_imu(0x6a).await);
            assert_eq!(sensor.0.ctrl1, 0x41);
            assert!(sensor.wake_imu(0x6a).await);
            assert_eq!(sensor.0.ctrl1, 0x40);
            sensor.0.fail = true;
            assert!(sensor.begin_imu().await.is_none());
            assert_eq!(sensor.0.ctrl1, 0x41);
            assert!(sensor.rotation(0x6b).await.is_none());
        });
    }
    #[test]
    fn stored_selection_precedes_the_bus() {
        for board in [Board::X3, Board::X4] {
            assert_eq!(
                Board::stored(Some(board.code()), || panic!("cache read")),
                Some(board)
            );
            for invalid in [None, Some(0), Some(3), Some(255)] {
                assert_eq!(Board::stored(invalid, || Some(board.code())), Some(board));
                assert_eq!(Board::stored(invalid, || invalid), None);
            }
        }
    }

    #[test]
    fn require_two_independent_passes() {
        use embedded_hal_async::i2c::{ErrorKind, ErrorType, Operation};
        struct Chips(u8);
        impl ErrorType for Chips {
            type Error = ErrorKind;
        }
        impl I2c for Chips {
            async fn transaction(
                &mut self,
                address: u8,
                ops: &mut [Operation<'_>],
            ) -> Result<(), Self::Error> {
                let [Operation::Write([register]), Operation::Read(out)] = ops else {
                    return Err(ErrorKind::Other);
                };
                match (address, *register) {
                    (0x55, 0x2c) if self.0 & 1 != 0 => out.copy_from_slice(&100u16.to_le_bytes()),
                    (0x55, 8) if self.0 & 1 != 0 => out.copy_from_slice(&2500u16.to_le_bytes()),
                    (0x68, 0) if self.0 & 2 != 0 => out[0] = 0xd9,
                    (0x6a, 0) if self.0 & 4 != 0 => out[0] = 5,
                    _ => return Err(ErrorKind::Bus),
                }
                Ok(())
            }
        }
        let score = |mask| embassy_futures::block_on(Sensors(Chips(mask)).probe());
        for a in 0u8..8 {
            for b in 0u8..8 {
                let expected = if a == 0 && b == 0 {
                    Some(Board::X4)
                } else if a.count_ones() >= 2 && b.count_ones() >= 2 {
                    Some(Board::X3)
                } else {
                    None
                };
                assert_eq!(identify(score(a), score(b)), expected);
            }
        }
    }
    #[test]
    fn write_sunday_and_reject_invalid_dates() {
        let mut date = Calendar {
            year: 2026,
            month: 12,
            day: 27,
            hour: 18,
            minute: 34,
            second: 12,
        };
        assert_eq!(
            date.registers(0),
            Some([0, 0x12, 0x34, 0x18, 7, 0x27, 0x12, 0x26])
        );
        assert!(date.registers(7).is_none());
        date.hour = 24;
        assert!(date.registers(1).is_none());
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
