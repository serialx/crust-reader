//! Half-duplex ID reads before the SPI peripheral takes ownership of SDA.
//! Ssd1677Probe.cpp:31-115,126-162 and XteinkDetect.cpp:52-90,141-180,
//! 202-267,273-364,460-550. An unrecognized ID must not select SSD2677.
use super::VersionBus;
use embedded_hal::delay::DelayNs;

pub trait Pins: VersionBus {
    fn select(&mut self, active: bool);
    fn reset(&mut self, high: bool);
    fn busy(&self) -> bool;
    fn direction(&mut self, output: bool, pull_up: bool);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Ssd1677(u8),
    Ssd2677,
    Uc8179(u8),
    Uc8279(u8),
}

pub struct Probe<'a, P, D>(pub &'a mut P, pub D);
impl<P: Pins, D: DelayNs> Probe<'_, P, D> {
    fn reset(&mut self, high: u32, low: u32, settle: u32) {
        if high != 0 {
            self.0.reset(true);
            self.1.delay_ms(high);
        }
        self.0.reset(false);
        self.1.delay_ms(low);
        self.0.reset(true);
        self.1.delay_ms(settle);
    }
    fn pulse(&mut self, us: u32) {
        self.0.clock(true);
        self.1.delay_us(us);
        self.0.clock(false);
        if us == 5 {
            self.1.delay_us(us);
        }
    }
    fn read<const N: usize>(&mut self, cmd: u8, us: u32) -> [u8; N] {
        self.0.direction(true, false);
        if us == 5 {
            self.0.select(true);
            self.0.command(true);
        } else {
            self.0.command(true);
            self.0.select(true);
        }
        self.1.delay_us(us);
        for bit in (0..8).rev() {
            self.0.data(cmd & (1 << bit) != 0);
            if us == 1 {
                self.1.delay_us(1);
            }
            self.pulse(us);
        }
        if us == 5 {
            self.0.direction(false, true);
            self.0.command(false);
        } else {
            self.0.command(false);
            self.0.direction(false, true);
        }
        self.1.delay_us(us);
        let mut out = [0; N];
        for byte in &mut out {
            for _ in 0..8 {
                if us == 1 {
                    self.1.delay_us(1);
                }
                *byte = *byte << 1 | u8::from(self.0.read());
                self.pulse(us);
            }
        }
        self.0.select(false);
        self.0.direction(true, false);
        out
    }

    pub fn sticky(&mut self) -> Panel {
        self.reset(0, 20, 10);
        let [rev] = self.read(0x70, 5);
        self.1.delay_ms(30);
        if rev == 7 || self.0.busy() {
            Panel::Ssd2677
        } else {
            Panel::Ssd1677(0)
        }
    }
    pub fn picco(&mut self) -> Panel {
        self.reset(0, 10, 40);
        let id = self.read::<10>(0x2e, 5);
        match id {
            [0xca, 0xfe, 0, 0x16, 0x77, 2, 16, 1, 0, 0x91]
            | [0, 0xaf, 0, 1, 0xaa, 9, 18, 32, 0x69, 0] => Panel::Ssd1677(1),
            [0xca, 0xfe, 0, 0x16, 0x77, ..] => Panel::Ssd1677(2),
            [b'W', b'0', b'4', b'0', b'B', b'3', 0, 0, 0, 0] => Panel::Ssd1677(3),
            _ => {
                self.reset(0, 10, 40);
                if self.read::<3>(0x70, 5) == [7, 1, 1] {
                    Panel::Ssd2677
                } else {
                    Panel::Ssd1677(0)
                }
            }
        }
    }

    fn pass(&mut self, low: u32) -> ([u8; 5], bool) {
        self.reset(2, low, 30);
        let [flags] = self.read(0x71, 1);
        (self.read(0x70, 1), flags != 255 && flags & 1 != 0)
    }
    pub fn pro(&mut self) -> Panel {
        let (v, driven) = self.pass(1);
        let first = driven && v != [v[0]; 5];
        let stock = v[..2] == [0, 0] && ultra(v[2]).is_some();
        self.1.delay_ms(2);
        let (again, second) = self.pass(if first || stock { 50 } else { 1 });
        let mut confirmed = v == again && (stock || first && second);
        if confirmed || driven {
            let data = self.read::<49>(0xa2, 1);
            if !confirmed && v == again && v == [255; 5] {
                confirmed = data[1] == 0xa5
                    || (data[1..] != [data[1]; 48] && self.read::<49>(0xa2, 1)[1..] == data[1..]);
            }
        }
        if confirmed {
            ultra(v[2]).unwrap_or(Panel::Uc8179(v[2]))
        } else {
            Panel::Ssd1677(0)
        }
    }

    // XteinkDetect.cpp:460-550. The last byte identifies the controller.
    // Classic uses a different sample edge from the Pro.
    fn classic_version(&mut self) -> u8 {
        self.0.command(true);
        for bit in (0..8).rev() {
            self.0.data(0x70 & (1 << bit) != 0);
            self.1.delay_us(1);
            self.0.clock(true);
            self.1.delay_us(1);
            self.0.clock(false);
        }
        self.0.command(false);
        self.1.delay_us(1);
        self.0.release();
        self.1.delay_us(2);
        let mut byte = 0;
        for _ in 0..3 {
            for _ in 0..8 {
                self.0.clock(false);
                self.1.delay_us(1);
                self.0.clock(true);
                self.1.delay_us(1);
                byte = byte << 1 | u8::from(self.0.read());
            }
            self.0.clock(false);
            self.1.delay_us(1);
        }
        byte
    }

    pub fn classic(&mut self, saved: Option<u8>) -> Panel {
        self.reset(10, 50, 50);
        for _ in 0..300 {
            self.1.delay_ms(1);
            if self.0.busy() {
                break;
            }
        }
        self.0.direction(true, false);
        self.0.select(true);
        let version = self.classic_version();
        self.0.select(false);
        ultra(version).unwrap_or(match saved {
            Some(1 | 11) => Panel::Uc8179(0),
            None | Some(2 | 12) => Panel::Uc8279(0),
            Some(_) => Panel::Ssd1677(0),
        })
    }
}

fn ultra(id: u8) -> Option<Panel> {
    match id {
        1 | 0x40 => Some(Panel::Uc8179(id)),
        2 | 3 | 0x41 | 0x42 | 0x67..=0x69 => Some(Panel::Uc8279(id)),
        _ => None,
    }
}
