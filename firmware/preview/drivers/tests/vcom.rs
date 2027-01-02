//! UcVcom.cpp:55-81. Do not accept unasserted, short or stuck
//! measurements as valid history on an automatic refresh.
use crust_drivers::panel::vcom::{Bus, measure, median};
use embassy_futures::block_on;

struct Wire {
    time: u32,
    until: u32,
    reply: Option<u8>,
    reads: usize,
    present: bool,
}
impl Bus for Wire {
    fn millis(&self) -> u32 {
        self.time
    }
    fn busy(&self) -> bool {
        (2..self.until).contains(&self.time)
    }
    async fn delay(&mut self, ms: u32) {
        self.time += ms;
    }
    async fn write(&mut self, cmd: u8, arg: u8) -> Option<()> {
        assert_eq!((cmd, arg, self.time), (0x80, 0x11, 0));
        self.present.then_some(())
    }
    async fn read(&mut self, cmd: u8) -> Option<u8> {
        assert_eq!(cmd, 0x81);
        assert!(!self.busy());
        self.reads += 1;
        self.reply
    }
}
fn model(until: u32, byte: u8) -> Wire {
    Wire {
        time: 0,
        until,
        reply: Some(byte),
        reads: 0,
        present: true,
    }
}

#[test]
fn a4_explicit_calibration_and_failed_automatic_measurement() {
    let mut bus = model(9300, 0x32);
    assert_eq!(block_on(measure(&mut bus, true, false)), Some(0x32));
    assert_eq!((bus.reads, bus.time), (1, 9302));
    let mut absent = model(0, 0x31);
    assert_eq!(block_on(measure(&mut absent, true, false)), None);
    assert_eq!((absent.reads, absent.time), (0, 11_000));
    let mut manual = model(0, 0x31);
    assert_eq!(block_on(measure(&mut manual, true, true)), Some(0x31));
    for (until, byte) in [(u32::MAX, 0x32), (100, 0x32), (0, 0x27), (9300, 0x47)] {
        assert_eq!(block_on(measure(&mut model(until, byte), true, true)), None);
    }
    assert_eq!(median([0x35, 0x2d, 0x32]), 0x32);
}

#[test]
fn x4_samples_once_after_an_eight_to_eleven_second_run() {
    let mut bus = model(9250, 0x14);
    assert_eq!(block_on(measure(&mut bus, false, false)), Some(0x14));
    assert_eq!((bus.reads, bus.time), (1, 9250));
    let mut failed = model(9250, 0x14);
    failed.present = false;
    assert_eq!(block_on(measure(&mut failed, false, false)), None);
    assert_eq!((failed.time, failed.reads), (0, 0));
    failed.present = true;
    failed.reply = None;
    assert_eq!(block_on(measure(&mut failed, false, false)), None);
    for (until, byte) in [(0, 0x14), (7999, 0x14), (11_001, 0x14), (9100, 0x29)] {
        assert_eq!(
            block_on(measure(&mut model(until, byte), false, false)),
            None
        );
    }
}
