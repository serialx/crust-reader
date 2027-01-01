//! The wire scripts below are independent transcriptions of the indicated
//! product operations. Unexpected transactions, missing writes, short reads,
//! or moving a delay over a transfer fail at the first differing step.
use crust_drivers::peripherals::{Bus, Chip, Clock, Motion, supply};
use embassy_futures::block_on;
use embedded_hal_async::{
    delay::DelayNs,
    i2c::{ErrorKind, ErrorType, I2c, Operation},
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

#[derive(Debug)]
enum Step {
    Tx(u8, Vec<u8>),
    Rx(u8, Vec<u8>, Vec<u8>),
    Wait(u32),
    Error,
}
use Step::*;
fn w(a: u8, p: &[u8]) -> Step {
    Tx(a, p.into())
}
fn r(a: u8, reg: u8, v: &[u8]) -> Step {
    Rx(a, vec![reg], v.into())
}
#[derive(Clone)]
struct Wire(Rc<RefCell<VecDeque<Step>>>);
fn model(steps: impl IntoIterator<Item = Step>) -> (Wire, Wire) {
    let wire = Wire(Rc::new(RefCell::new(steps.into_iter().collect())));
    (wire.clone(), wire)
}
impl Wire {
    fn next(&self) -> Step {
        self.0
            .borrow_mut()
            .pop_front()
            .expect("transaction after end of reference")
    }
    fn done(&self) {
        assert!(self.0.borrow().is_empty(), "{:?}", self.0.borrow());
    }
}
impl ErrorType for Wire {
    type Error = ErrorKind;
}
impl I2c for Wire {
    async fn transaction(
        &mut self,
        addr: u8,
        ops: &mut [Operation<'_>],
    ) -> Result<(), Self::Error> {
        match (self.next(), ops) {
            (Tx(a, v), [Operation::Write(p)]) => {
                assert_eq!(addr, a);
                assert_eq!(*p, v);
            }
            (Rx(a, v, data), [Operation::Write(p), Operation::Read(out)]) => {
                assert_eq!(addr, a);
                assert_eq!(*p, v);
                out.copy_from_slice(&data);
            }
            (Error, _) => return Err(ErrorKind::Bus),
            (step, _) => panic!("incorrect transaction shape for {step:?}"),
        }
        Ok(())
    }
}
impl DelayNs for Wire {
    async fn delay_ns(&mut self, ns: u32) {
        let Wait(us) = self.next() else {
            panic!("unexpected wait")
        };
        assert_eq!(ns, us * 1000);
    }
}

#[test]
fn rtc_layout_and_low_voltage() {
    block_on(async {
        // Rtc.cpp:104-144,150-216.
        for (chip, a, start) in [
            (Clock::Pcf8563, 81, 2),
            (Clock::Pcf85063, 81, 4),
            (Clock::Rx8130, 50, 16),
        ] {
            let rx = chip == Clock::Rx8130;
            let mut expected = vec![r(a, if rx { 30 } else { 0 }, &[0])];
            if chip == Clock::Pcf8563 {
                expected.push(w(a, &[13, 0]));
            }
            if rx {
                expected.push(r(a, 29, &[0]));
            }
            let mut raw = [0x59, 0x45, 0x13, 0x31, 4, 0x12, 0x26];
            if rx {
                raw.swap(3, 4);
            }
            expected.push(r(a, start, &raw));
            raw[0] |= 128;
            expected.push(if rx {
                r(a, 29, &[2])
            } else {
                r(a, start, &raw)
            });
            let (mut wire, mut delay) = model(expected);
            let b = &mut Bus(&mut wire);
            chip.begin(b, a, &mut delay).await.unwrap();
            let t = chip.now(b, a).await.unwrap();
            assert_eq!(
                (t.year, t.month, t.day, t.hour, t.minute, t.second),
                (2026, 12, 31, 13, 45, 59)
            );
            assert!(chip.now(b, a).await.is_none());
            wire.done();
            let (mut wire, mut delay) =
                model([Error, Wait(10000), Error, Wait(10000), Error, Wait(10000)]);
            assert!(
                chip.begin(&mut Bus(&mut wire), a, &mut delay)
                    .await
                    .is_none()
            );
            wire.done();
        }
    })
}
#[test]
fn motion_probe_sample_and_off() {
    block_on(async {
        // Imu.cpp:185-219,287-375,383-420,469-495.
        for (id, a, init, read, sleep) in [
            (
                1,
                106,
                vec![
                    r(106, 15, &[106]),
                    w(106, &[18, 68]),
                    w(106, &[16, 64]),
                    w(106, &[17, 64]),
                ],
                vec![r(106, 34, &[1, 0, 2, 0, 3, 0]), r(106, 40, &[0; 6])],
                vec![w(106, &[16, 0]), w(106, &[17, 0])],
            ),
            (
                2,
                107,
                vec![
                    r(107, 0, &[5]),
                    w(107, &[8, 0]),
                    w(107, &[2, 64]),
                    w(107, &[3, 6]),
                    w(107, &[4, 86]),
                    w(107, &[8, 3]),
                ],
                vec![r(107, 59, &[1, 0, 2, 0, 3, 0]), r(107, 53, &[0; 6])],
                vec![w(107, &[8, 0]), w(107, &[2, 65])],
            ),
            (
                3,
                25,
                vec![
                    r(25, 15, &[17]),
                    r(25, 112, &[40]),
                    w(25, &[32, 7]),
                    w(25, &[31, 1]),
                    w(25, &[33, 0]),
                    w(25, &[34, 0]),
                    w(25, &[35, 128]),
                    w(25, &[36, 0]),
                    w(25, &[37, 0]),
                    w(25, &[46, 0]),
                    w(25, &[32, 87]),
                    Wait(10000),
                ],
                vec![r(25, 39, &[8]), r(25, 168, &[0; 6])],
                vec![w(25, &[32, 7])],
            ),
            (
                4,
                104,
                vec![
                    r(104, 0, &[36]),
                    r(104, 33, &[1]),
                    r(104, 33, &[1]),
                    w(104, &[124, 0]),
                    Wait(500),
                    w(104, &[64, 168]),
                    w(104, &[65, 0]),
                    w(104, &[66, 168]),
                    w(104, &[67, 2]),
                    w(104, &[125, 6]),
                ],
                vec![r(104, 12, &[0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 3, 0])],
                vec![w(104, &[125, 0]), w(104, &[124, 1])],
            ),
        ] {
            let (mut wire, mut delay) = model(init.into_iter().chain(read).chain(sleep));
            let b = &mut Bus(&mut wire);
            let mut m = Motion::begin(b, &mut delay, id, a).await.unwrap();
            let xy = m
                .tilt(b, &mut delay, &[], [true, true, false])
                .await
                .unwrap();
            if m.chip == Chip::Sc7a20 {
                assert_eq!(xy, [0.; 2]);
            } else {
                assert_eq!(xy[0], -2. * xy[1]);
            }
            m.sleep(b).await.unwrap();
            wire.done();
            let (mut wire, mut delay) = model((0..if id == 1 { 1 } else { 2 }).map(|_| Error));
            assert!(
                Motion::begin(&mut Bus(&mut wire), &mut delay, id, a)
                    .await
                    .is_none()
            );
            wire.done();
        }
    })
}
#[test]
fn fuel_and_charger() {
    block_on(async {
        // BatteryMonitor.cpp:487-569,675-711,839-869.
        for (kind, addr, steps, percent) in [
            (0, 85, vec![r(85, 44, &[75, 0])], 75),
            (
                1,
                99,
                vec![r(99, 8, &[0]), r(99, 0, &[13]), r(99, 4, &[68])],
                68,
            ),
            (2, 52, vec![r(52, 164, &[58])], 58),
            (
                3,
                98,
                vec![r(98, 2, &[0x32, 0, 40, 128, 0, 0, 0]), r(98, 10, &[0])],
                42,
            ),
        ] {
            let (mut wire, _) = model(steps.into_iter().chain([Error]));
            assert_eq!(
                supply::percentage(&mut Bus(&mut wire), addr, kind).await,
                Some(percent)
            );
            assert_eq!(
                supply::percentage(&mut Bus(&mut wire), addr, kind).await,
                None
            );
            wire.done();
        }
        let (mut wire, _) = model([Error, r(73, 10, &[73]), Error, Error]);
        assert_eq!(supply::charger(&mut Bus(&mut wire), 3).await, Some(73));
        assert_eq!(supply::charger(&mut Bus(&mut wire), 3).await, None);
        wire.done();
        let (mut wire, _) = model([
            r(3, 8, &[0]),
            r(3, 11, &[0]),
            r(3, 5, &[0]),
            r(3, 2, &[0]),
            w(3, &[2, 62]),
            r(3, 6, &[0]),
            w(3, &[6, 128]),
            r(3, 1, &[0]),
            r(3, 4, &[0]),
            w(3, &[4, 170]),
            r(3, 12, &[0]),
            r(3, 13, &[0]),
            w(3, &[13, 72]),
        ]);
        assert_eq!(supply::charger(&mut Bus(&mut wire), 3).await, Some(3));
        wire.done();
        assert_eq!(supply::picco([0, 1906, 3000], 0), 50);
        assert_eq!(supply::picco([2153, 2154, 2155], 8), 100);
        assert_eq!(supply::picco([1650; 3], 0), 0);
    })
}
#[test]
fn display_rails() {
    block_on(async {
        // Axp2101.h:87-123, MetalioEInk4Board.h:83-124.
        let (mut wire, _) = model([
            r(52, 48, &[2]),
            w(52, &[48, 3]),
            r(52, 162, &[0]),
            w(52, &[162, 1]),
            r(52, 148, &[0]),
            w(52, &[148, 28]),
            r(52, 144, &[1]),
            w(52, &[144, 5]),
            r(52, 144, &[5]),
            w(52, &[144, 1]),
            Error,
        ]);
        let b = &mut Bus(&mut wire);
        supply::axp2101(b, true).await.unwrap();
        supply::axp2101(b, false).await.unwrap();
        assert!(supply::axp2101(b, true).await.is_none());
        wire.done();
        let (mut wire, mut delay) = model([
            r(32, 2, &[0; 2]),
            r(32, 6, &[0; 2]),
            r(32, 4, &[0; 2]),
            w(32, &[2, 64, 8]),
            w(32, &[6, 128, 17]),
            w(32, &[4, 0, 0]),
            r(32, 2, &[64, 8]),
            w(32, &[2, 96, 8]),
            Wait(10000),
            r(32, 2, &[96, 8]),
            w(32, &[2, 96, 10]),
            Wait(120000),
            Error,
            Error,
        ]);
        let b = &mut Bus(&mut wire);
        supply::metalio(b, &mut delay).await.unwrap();
        assert!(supply::metalio(b, &mut delay).await.is_none());
        assert!(supply::paper(b, &mut delay).await.is_none());
        wire.done();
    })
}
