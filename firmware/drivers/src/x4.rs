//! Xteink C3 X4 fingerprint. Sample SDA before SPI takes the display pins.
//! The OEM screenType is diagnostic only. XteinkDetect.cpp:107–181, 281–366.
use embedded_hal_async::delay::DelayNs;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Controller {
    Ssd1677,
    Uc8179(u8),
    Uc8279(u8),
}

pub trait Probe {
    fn reset(&mut self, high: bool);
    fn read(&mut self, command: u8, reply: &mut [u8]);
}

struct Pass {
    flags: u8,
    version: [u8; 5],
}

fn uc8279(id: u8) -> bool {
    matches!(id, 2 | 3 | 0x41 | 0x42 | 0x67..=0x69)
}

impl Pass {
    async fn read(bus: &mut impl Probe, delay: &mut impl DelayNs, pulse: u32) -> Self {
        bus.reset(true);
        delay.delay_ms(2).await;
        bus.reset(false);
        delay.delay_ms(pulse).await;
        bus.reset(true);
        delay.delay_ms(30).await;
        let mut flags = [0];
        let mut version = [0; 5];
        bus.read(0x71, &mut flags);
        bus.read(0x70, &mut version);
        Self {
            flags: flags[0],
            version,
        }
    }

    fn idle(&self) -> bool {
        self.flags != 0xff && self.flags & 1 != 0
    }

    fn signature(&self) -> bool {
        self.idle() && self.version != [self.version[0]; 5]
    }

    fn stock(&self) -> bool {
        let [a, b, id, ..] = self.version;
        a == 0 && b == 0 && (matches!(id, 1 | 0x40) || uc8279(id))
    }
}

fn mtp(bus: &mut impl Probe) -> [u8; 48] {
    let mut reply = [0; 49];
    bus.read(0xa2, &mut reply);
    // Byte zero is a dummy read, including on a repeat.
    reply[1..].try_into().unwrap()
}

pub async fn identify(bus: &mut impl Probe, delay: &mut impl DelayNs) -> Controller {
    let first = Pass::read(bus, delay, 1).await;
    delay.delay_ms(2).await;
    let pulse = if first.signature() || first.stock() {
        50
    } else {
        1
    };
    let second = Pass::read(bus, delay, pulse).await;
    let agree = first.version == second.version;
    let confirmed = agree && (first.stock() || (first.signature() && second.signature()));
    if !confirmed && !first.idle() {
        return Controller::Ssd1677;
    }

    // The product also reads this block on an ordinary positive match.
    let header = mtp(bus);
    if !confirmed {
        if !agree || first.version != [0xff; 5] {
            return Controller::Ssd1677;
        }
        if header[0] != 0xa5 && (header == [header[0]; 48] || header != mtp(bus)) {
            return Controller::Ssd1677;
        }
    }
    let id = first.version[2];
    if uc8279(id) {
        Controller::Uc8279(id)
    } else {
        Controller::Uc8179(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Controller::*;
    use alloc::{collections::VecDeque, vec, vec::Vec};
    use embassy_futures::block_on;

    #[derive(Default)]
    struct Clock(Vec<u32>);
    impl DelayNs for Clock {
        async fn delay_ns(&mut self, ns: u32) {
            self.0.push(ns / 1_000_000);
        }
    }

    struct Panel {
        reads: VecDeque<(u8, Vec<u8>)>,
        levels: Vec<bool>,
    }
    impl Probe for Panel {
        fn reset(&mut self, high: bool) {
            self.levels.push(high);
        }
        fn read(&mut self, command: u8, reply: &mut [u8]) {
            let (expected, bytes) = self.reads.pop_front().unwrap();
            assert_eq!(command, expected);
            reply.copy_from_slice(&bytes);
        }
    }

    fn check(a: Pass, b: Pass, pulse: u32, headers: &[[u8; 48]], expected: Controller) {
        let mut reads = VecDeque::from([
            (0x71, vec![a.flags]),
            (0x70, a.version.to_vec()),
            (0x71, vec![b.flags]),
            (0x70, b.version.to_vec()),
        ]);
        for (i, header) in headers.iter().enumerate() {
            let mut data = vec![i as u8];
            data.extend_from_slice(header);
            reads.push_back((0xa2, data));
        }
        let mut panel = Panel {
            reads,
            levels: vec![],
        };
        let mut clock = Clock::default();
        assert_eq!(block_on(identify(&mut panel, &mut clock)), expected);
        assert!(panel.reads.is_empty());
        assert_eq!(panel.levels, [true, false, true, true, false, true]);
        assert_eq!(clock.0, [2, 1, 30, 2, 2, pulse, 30]);
    }

    #[test]
    fn stock_ids_and_unknown_replies() {
        let ver = |id, flags| Pass {
            flags,
            version: [0, 0, id, 255, 255],
        };
        for id in 0..=255 {
            let known = match id {
                1 | 0x40 => Some(Uc8179(id)),
                2 | 3 | 0x41 | 0x42 | 0x67 | 0x68 | 0x69 => Some(Uc8279(id)),
                _ => None,
            };
            if let Some(controller) = known {
                check(ver(id, 0), ver(id, 0xff), 50, &[[0; 48]], controller);
            } else {
                check(ver(id, 0x12), ver(id, 0xff), 1, &[], Ssd1677);
            }
            check(
                ver(id, 0x13),
                ver(id, 1),
                50,
                &[[0; 48]],
                known.unwrap_or(Uc8179(id)),
            );
        }
        check(ver(1, 0x13), ver(2, 0x13), 50, &[[0xa5; 48]], Ssd1677);
        check(ver(7, 1), ver(7, 0xfe), 50, &[[0; 48]], Ssd1677);
    }

    #[test]
    fn floating_bus_requires_positive_mtp_evidence() {
        let pass = |flags, v| Pass {
            flags,
            version: [v; 5],
        };
        let blank = || pass(0x13, 255);
        for v in [0, 255] {
            check(pass(v, v), pass(v, v), 1, &[], Ssd1677);
            check(blank(), blank(), 1, &[[v; 48]], Ssd1677);
        }
        check(blank(), pass(0, 0), 1, &[[0xa5; 48]], Ssd1677);
        check(blank(), pass(0, 255), 1, &[[0xa5; 48]], Uc8179(255));
        let mut header = [0; 48];
        header[26] = 1;
        check(blank(), blank(), 1, &[header, header], Uc8179(255));
        check(blank(), blank(), 1, &[header, [0; 48]], Ssd1677);
    }
}
