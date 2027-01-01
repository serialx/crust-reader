//! Half-duplex wire trace. Check each command, clock count, turnaround and
//! reset dwell against XteinkDetect.cpp:52-90,141-180,202-267,273-364 and
//! Ssd1677Probe.cpp:31-115,126-162.
use crust_drivers::panel::{
    VersionBus,
    identify::{Panel::*, Pins, Probe},
};
use embedded_hal::delay::DelayNs;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

#[derive(Default)]
struct Delays(Vec<u32>);
impl DelayNs for RcTime {
    fn delay_ns(&mut self, ns: u32) {
        if ns >= 1_000_000 {
            self.0.borrow_mut().0.push(ns / 1_000_000);
        } else {
            assert!(matches!(ns, 1_000 | 2_000 | 5_000));
        }
    }
}
#[derive(Clone, Default)]
struct RcTime(Rc<RefCell<Delays>>);

#[derive(Default)]
struct Wire {
    stream: RefCell<VecDeque<bool>>,
    commands: Vec<u8>,
    resets: Vec<bool>,
    cmd: u8,
    high: bool,
    output: bool,
    selected: bool,
    pulses: usize,
    samples: usize,
}
impl Wire {
    fn reply(&mut self, data: &[u8]) {
        for b in data {
            for bit in (0..8).rev() {
                self.stream.get_mut().push_back(b & (1 << bit) != 0);
            }
        }
    }
    fn complete(&self, expected: &[u8]) {
        assert_eq!(self.commands, expected);
        assert!(!self.selected);
        assert!(self.stream.borrow().is_empty());
    }
}
impl VersionBus for Wire {
    fn clock(&mut self, high: bool) {
        assert!(self.selected);
        self.pulses += usize::from(high);
    }
    fn data(&mut self, bit: bool) {
        assert!(self.selected && self.output);
        self.cmd = self.cmd << 1 | u8::from(bit);
    }
    fn read(&self) -> bool {
        assert!(self.selected && !self.output);
        self.stream.borrow_mut().pop_front().unwrap()
    }
    fn command(&mut self, active: bool) {
        if !active {
            assert_eq!(self.pulses, 8);
            self.commands.push(self.cmd);
        }
    }
    fn release(&mut self) {
        self.output = false;
    }
}
impl Pins for Wire {
    fn select(&mut self, active: bool) {
        assert_ne!(self.selected, active);
        self.selected = active;
        if active {
            self.pulses = 0;
            self.samples = self.stream.borrow().len();
        } else {
            assert_eq!(self.pulses, 8 + self.samples - self.stream.borrow().len());
        }
    }
    fn reset(&mut self, high: bool) {
        self.resets.push(high);
    }
    fn busy(&self) -> bool {
        self.high
    }
    fn direction(&mut self, output: bool, pull_up: bool) {
        if !output {
            assert!(pull_up);
        }
        self.output = output;
    }
}
#[test]
fn packed_panels_require_a_reply_or_the_sticky_idle_level() {
    for (byte, high, expected) in [
        (7, false, Ssd2677),
        (255, false, Ssd1677(0)),
        (0, true, Ssd2677),
    ] {
        let mut w = Wire {
            high,
            ..Wire::default()
        };
        w.reply(&[byte]);
        let d = RcTime::default();
        assert_eq!(Probe(&mut w, d.clone()).sticky(), expected);
        assert_eq!(w.resets, [false, true]);
        assert_eq!(d.0.borrow().0, [20, 10, 30]);
        w.complete(&[0x70]);
    }
    for (rev, expected) in [([7, 1, 1], Ssd2677), ([7, 0, 1], Ssd1677(0))] {
        let mut w = Wire::default();
        w.reply(&[255; 10]);
        w.reply(&rev);
        let d = RcTime::default();
        assert_eq!(Probe(&mut w, d.clone()).picco(), expected);
        assert_eq!(d.0.borrow().0, [10, 40, 10, 40]);
        w.complete(&[0x2e, 0x70]);
    }
    for (id, panel) in [
        ([0xca, 0xfe, 0, 22, 119, 2, 16, 1, 0, 145], 1),
        ([0xca, 0xfe, 0, 22, 119, 0, 0, 0, 0, 0], 2),
        (*b"W040B3\0\0\0\0", 3),
    ] {
        let mut w = Wire::default();
        w.reply(&id);
        assert_eq!(Probe(&mut w, RcTime::default()).picco(), Ssd1677(panel));
        w.complete(&[0x2e]);
    }
}
#[test]
fn pro_uses_two_consistent_reads_and_classic_uses_the_saved_fallback() {
    for (id, expected) in [(1, Uc8179(1)), (0x67, Uc8279(0x67)), (0xff, Ssd1677(0))] {
        let mut w = Wire::default();
        let message = if id == 255 {
            [255; 6]
        } else {
            [0x13, 0, 0, id, 255, 255]
        };
        w.reply(&message);
        w.reply(&message);
        if id != 255 {
            w.reply(&[0; 49]);
        }
        let d = RcTime::default();
        assert_eq!(Probe(&mut w, d.clone()).pro(), expected);
        assert_eq!(
            d.0.borrow().0,
            [2, 1, 30, 2, 2, if id == 255 { 1 } else { 50 }, 30]
        );
        if id != 255 {
            w.complete(&[0x71, 0x70, 0x71, 0x70, 0xa2]);
        } else {
            w.complete(&[0x71, 0x70, 0x71, 0x70]);
        }
    }
    for (id, saved, expected) in [
        (0x68, Some(1), Uc8279(0x68)),
        (255, Some(1), Uc8179(0)),
        (255, None, Uc8279(0)),
        (255, Some(0), Ssd1677(0)),
    ] {
        let mut w = Wire {
            high: true,
            ..Wire::default()
        };
        w.reply(&[0, 0, id]);
        let d = RcTime::default();
        assert_eq!(Probe(&mut w, d.clone()).classic(saved), expected);
        assert_eq!(d.0.borrow().0, [10, 50, 50, 1]);
        w.complete(&[0x70]);
    }
}
