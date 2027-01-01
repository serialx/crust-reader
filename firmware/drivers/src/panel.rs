//! X3 panels share the same pins. Only an explicit VER[2] of 0x66
//! identifies a UC8279D. Default to UC8253 on a floating or uncertain bus.
use embedded_hal::delay::DelayNs;

pub mod identify;
pub mod ready;
pub mod vcom;

/// The guest never gets these pins. The board releases SDA between the
/// command and response. The SPI driver takes the pads after this call.
pub trait VersionBus {
    fn clock(&mut self, high: bool);
    fn data(&mut self, high: bool);
    fn read(&self) -> bool;
    fn command(&mut self, active: bool);
    fn release(&mut self);
}

pub fn uc8279(bus: &mut impl VersionBus, mut delay: impl DelayNs) -> bool {
    read_three(bus, &mut delay)[2] == 0x66
}

fn read_three(bus: &mut impl VersionBus, delay: &mut impl DelayNs) -> [u8; 3] {
    bus.command(true);
    for bit in (0..8).rev() {
        bus.data(0x70 & (1 << bit) != 0);
        delay.delay_us(1);
        bus.clock(true);
        delay.delay_us(1);
        bus.clock(false);
    }
    bus.command(false);
    delay.delay_us(1);
    bus.release();
    delay.delay_us(2);
    let mut ver = [0u8; 3];
    for b in &mut ver {
        for _ in 0..8 {
            bus.clock(false);
            delay.delay_us(1);
            bus.clock(true);
            delay.delay_us(1);
            *b = *b << 1 | u8::from(bus.read());
        }
        bus.clock(false);
        delay.delay_us(1);
    }
    ver
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Pins {
        bits: u32,
        ticks: u8,
        sent: u8,
        cmd: bool,
        released: bool,
    }
    impl VersionBus for Pins {
        fn clock(&mut self, high: bool) {
            self.ticks += u8::from(high);
        }
        fn data(&mut self, high: bool) {
            assert!(self.cmd && !self.released);
            self.sent = self.sent << 1 | u8::from(high);
        }
        fn read(&self) -> bool {
            assert!(!self.cmd && self.released);
            self.bits & (1 << (32 - self.ticks)) != 0
        }
        fn command(&mut self, active: bool) {
            self.cmd = active;
        }
        fn release(&mut self) {
            assert_eq!(self.ticks, 8);
            self.released = true;
        }
    }
    struct Clock;
    impl DelayNs for Clock {
        fn delay_ns(&mut self, _: u32) {}
    }
    #[test]
    fn probe_reads_the_last_byte_including_floating_bus() {
        for (bits, expected) in [
            (0xaa5566, true),
            (0x660000, false),
            (0xffffff, false),
            (0x65, false),
        ] {
            let mut pins = Pins {
                bits,
                ticks: 0,
                sent: 0,
                cmd: false,
                released: false,
            };
            assert_eq!(uc8279(&mut pins, Clock), expected);
            assert_eq!((pins.ticks, pins.sent), (32, 0x70));
        }
    }
}
