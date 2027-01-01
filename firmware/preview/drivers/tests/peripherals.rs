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
    Receive(u8, Vec<u8>),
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
            (Receive(a, data), [Operation::Read(out)]) => {
                assert_eq!(addr, a);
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
fn cw2017_only_programs_a_known_mismatch_then_waits_for_version_and_soc() {
    // BatteryMonitor.cpp:319-411. Give every byte a distinct value to
    // expose reordering. The image builder takes BATINFO from lines 309-314.
    let profile = core::array::from_fn(|i| 80 - i as u8);
    let a = 0x63;
    let initial = || [r(a, 8, &[0]), r(a, 0, &[13]), r(a, 11, &[128])];
    let mut trace = Vec::from(initial());
    trace.extend([r(a, 16, &[80]), r(a, 17, &[0])]);
    for i in 0..80 {
        trace.push(w(a, &[16 + i, 80 - i]));
    }
    trace.extend([w(a, &[11, 128]), Wait(20_000)]);
    for mode in [0xf0, 0x30, 0] {
        trace.extend([w(a, &[8, mode]), Wait(20_000)]);
    }
    trace.extend([
        r(a, 0, &[0xa0]),
        Wait(20_000),
        r(a, 0, &[15]),
        r(a, 4, &[255]),
        Wait(100_000),
        r(a, 4, &[100]),
    ]);
    trace.extend(initial());
    trace.extend((0..80).map(|i| r(a, 16 + i, &[80 - i])));
    trace.push(r(a, 4, &[77]));
    trace.extend(initial());
    trace.extend([r(a, 16, &[80]), Error]);
    block_on(async {
        let (mut wire, mut delay) = model(trace);
        for expect in [Some(()), Some(()), None] {
            assert_eq!(
                supply::cw2017(&mut Bus(&mut wire), &mut delay, a, &profile).await,
                expect
            );
        }
        wire.done();
    })
}

#[test]
fn cw2015_wake_upload_readback_and_failed_resident_read() {
    // BatteryMonitor.cpp:428-472. Read in bursts of eight, write in
    // single bytes. A matching resident profile with UFG clear stays put.
    let profile = core::array::from_fn(|i| i as u8 + 1);
    let a = 0x62;
    let mut trace = vec![r(a, 10, &[0xc0]), w(a, &[10, 0])];
    trace.extend((0..8).map(|i| r(a, 16 + 8 * i, &[0; 8])));
    trace.extend([r(a, 8, &[0x80]), r(a, 10, &[0x21])]);
    trace.extend((0..64).map(|i| w(a, &[16 + i, 1 + i])));
    trace.extend([
        w(a, &[8, 0x82]),
        w(a, &[10, 0x2f]),
        Wait(20_000),
        w(a, &[10, 0x20]),
    ]);
    let readback = || {
        profile
            .as_chunks::<8>()
            .0
            .iter()
            .enumerate()
            .map(|(i, part)| r(a, 16 + 8 * i as u8, part))
    };
    trace.extend(readback());
    trace.extend([r(a, 8, &[0x82]), r(a, 10, &[0])]);
    trace.extend(readback());
    trace.extend([r(a, 10, &[0]), r(a, 16, &[0; 8]), Error]);
    block_on(async {
        let (mut wire, mut delay) = model(trace);
        for expect in [Some(()), Some(()), None] {
            assert_eq!(
                supply::cw2015(&mut Bus(&mut wire), &mut delay, a, &profile).await,
                expect
            );
        }
        wire.done();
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

#[test]
fn metalio_disables_amplifier_before_the_full_shutdown_train() {
    // MetalioEInk4Board.h:43-52,150-152,163-177. USB holds the board up
    // for the full 5 s. Preserve unrelated bits on every latch write.
    block_on(async {
        let mut trace = vec![
            r(32, 2, &[0x13, 2]),
            w(32, &[2, 0x11, 2]),
            r(32, 2, &[0x11, 2]),
            w(32, &[2, 1, 2]),
            r(32, 2, &[1, 2]),
            w(32, &[2, 0x41, 2]),
            r(32, 2, &[0x41, 2]),
            w(32, &[2, 0x61, 2]),
        ];
        for _ in 0..25 {
            trace.extend([
                r(32, 2, &[0x61, 2]),
                w(32, &[2, 0x61, 10]),
                Wait(100_000),
                r(32, 2, &[0x61, 10]),
                w(32, &[2, 0x61, 2]),
                Wait(100_000),
            ]);
        }
        trace.extend([r(32, 2, &[0x61, 2]), w(32, &[2, 0x61, 10]), Error]);
        let (mut wire, mut delay) = model(trace);
        supply::metalio_off(&mut Bus(&mut wire), &mut delay)
            .await
            .unwrap();
        assert!(
            supply::metalio_off(&mut Bus(&mut wire), &mut delay)
                .await
                .is_none()
        );
        wire.done();
    })
}

#[test]
fn five_digitizers_read_acknowledge_and_fail_closed() {
    use crust_drivers::peripherals::touch::{Controller::*, *};
    block_on(async {
        // InputManager.cpp:3165-3316,1766-1936,2124-2189,2490-2545.
        let mut gsl = [0; 24];
        gsl[..12].copy_from_slice(&[2, 0, 0, 0, 45, 0, 123, 0x10, 32, 0, 0xa0, 0x23]);
        let mut tma = [0; 17];
        tma[..13].copy_from_slice(&[17, 0, 1, 0, 0, 1, 0, 0, 0, 123, 0, 45, 0]);
        for (kind, a, script) in [
            (
                Gt911,
                93,
                vec![
                    Rx(93, vec![129, 78], vec![129]),
                    Rx(93, vec![129, 80], vec![123, 0, 45, 0, 0, 0, 0, 0]),
                    w(93, &[129, 78, 0]),
                ],
            ),
            (Ft5x06, 56, vec![r(56, 2, &[1, 0, 123, 0, 45])]),
            (Cst816, 21, vec![r(21, 2, &[1, 0x80, 123, 16, 45])]),
            (Gslx680, 64, vec![r(64, 128, &gsl)]),
            (
                Tma525,
                36,
                vec![Receive(36, vec![17, 0]), Receive(36, tma.into())],
            ),
        ] {
            let (mut wire, _) = model(script.into_iter().chain([Error]));
            let b = &mut Bus(&mut wire);
            let got = kind.poll(b, a).await.unwrap();
            let native = match kind {
                Gslx680 => [664, 515],
                Tma525 => [357, 755],
                _ => [123, 45],
            };
            assert_eq!(got.point, Some(native));
            assert!(!got.home);
            assert!(kind.poll(b, a).await.is_none());
            wire.done();
        }
        let (mut wire, _) = model([
            Rx(93, vec![129, 78], vec![129]),
            Error,
            w(93, &[129, 78, 0]),
            r(21, 2, &[1, 0, 40, 3, 132]),
            r(21, 2, &[1, 0, 190, 3, 132]),
            w(56, &[0, 0]),
            r(56, 163, &[0; 6]),
            w(56, &[164, 0]),
            Error,
        ]);
        let b = &mut Bus(&mut wire);
        assert!(Gt911.poll(b, 93).await.is_none());
        assert!(Cst816.poll(b, 21).await.unwrap().home);
        assert_eq!(Cst816.poll(b, 21).await.unwrap().keys, 32);
        ft_start(b, 56).await.unwrap();
        assert!(ft_start(b, 56).await.is_none());
        wire.done();
    });
}

#[test]
fn suppress_contact_until_lift_and_map_rotated_coordinates() {
    use crust_drivers::peripherals::touch::*;
    let g = Geometry {
        min: [0, 0],
        max: [799, 479],
        swap: true,
        flip: [true, false],
    };
    let point = |p| Report {
        point: Some(p),
        ..Report::default()
    };
    let mut d = Gesture::default();
    d.sample(&g, point([0, 0]), 10);
    let e = d.take();
    assert_eq!(e.start, [1., 0.]);
    assert_ne!(e.flags & DOWN, 0);
    // No report (for instance a failed read) is neither a tap nor a lift.
    assert_eq!(d.take().flags, HELD | CANDIDATE);
    d.sample(&g, point([0, 0]), 510);
    assert_ne!(d.take().flags & LONG, 0);
    d.suppress();
    d.sample(&g, Report::default(), 520);
    assert_eq!(d.take().flags, RELEASE);
    d.sample(&g, point([100, 100]), 600);
    d.sample(&g, point([110, 200]), 630);
    d.sample(&g, Report::default(), 660);
    assert_eq!(d.take().flags, DOWN | RELEASE | SWIPE);
    d.sample(&g, point([100, 100]), 700);
    d.sample(&g, Report::default(), 710);
    assert_eq!(d.take().flags, DOWN | RELEASE | TAP);
}

#[test]
fn light_and_motor_controls_preserve_channel_order() {
    use crust_drivers::peripherals::light::*;
    // FrontlightManager.cpp:53-81,318-400,538-599,624-678.
    assert_eq!(pwm(100, 25, &[65535; 101]), [767, 256]);
    assert_eq!(pwm(1, 100, &[0; 101]), [0, 1]);
    assert_eq!(motor(false, 255, 255), 0);
    assert_eq!(motor(true, 128, 127), 64);
    let mut factory = [0; 6];
    factory[3..].copy_from_slice(&[0xbb, 4, 8]);
    assert_eq!(eego_uid(factory), 0xbb0408);
    assert!(!eego_lit(eego_uid(factory)));
    factory[5] += 1;
    assert!(eego_lit(eego_uid(factory)));
    assert_eq!(blend(&[15; 400], 9., 100), [0, 15, 0, 15]);
    block_on(async {
        let (mut wire, mut delay) = model([
            r(110, 19, &[255]),
            w(110, &[19, 247]),
            r(110, 22, &[1]),
            w(110, &[22, 193]),
            w(110, &[52, 136, 19]),
            w(110, &[48, 255, 31]),
            Error,
            w(54, &[3, 0]),
            w(54, &[4, 0]),
            Error,
            w(56, &[3, 11]),
            w(56, &[4, 12]),
            r(56, 5, &[128]),
            w(56, &[5, 141]),
            r(56, 6, &[0]),
            w(56, &[6, 14]),
            r(56, 0, &[16]),
            w(56, &[0, 4]),
            r(56, 0, &[4]),
            w(56, &[0, 6]),
            Error,
        ]);
        let b = &mut Bus(&mut wire);
        paper_setup(b).await.unwrap();
        paper(b, 100).await.unwrap();
        assert!(paper(b, 0).await.is_none());
        eego(b, &mut delay, false, 0, 50, &[0.; 101]).await.unwrap();
        assert!(
            eego(b, &mut delay, false, 75, 50, &[0.; 101])
                .await
                .is_none()
        );
        picco(b, &mut delay, false, Some([11, 12, 13, 14]))
            .await
            .unwrap();
        assert!(picco(b, &mut delay, false, None).await.is_none());
        wire.done();
    })
}

#[test]
fn a4_light_starts_dark_and_preserves_the_control_bits() {
    // FrontlightManager.cpp:318-348,395-401. All-warm at maximum.
    use crust_drivers::peripherals::light::eego;
    let a = 0x36;
    let (mut wire, mut delay) = model([
        Wait(2_000),
        w(a, &[]),
        w(a, &[0x50, 3]),
        r(a, 1, &[0x87]),
        w(a, &[1, 0x80]),
        w(a, &[2, 0x38]),
        r(a, 5, &[0x9f]),
        w(a, &[5, 0x90]),
        r(a, 6, &[0x40]),
        w(a, &[6, 0x50]),
        r(a, 0, &[0xff]),
        w(a, &[0, 0xeb]),
        r(a, 0, &[0xeb]),
        w(a, &[0, 0xe0]),
        Wait(2_000),
        w(a, &[3, 0]),
        w(a, &[4, 0]),
        r(a, 0, &[0xe0]),
        w(a, &[0, 0x60]),
        Wait(2_000),
        w(a, &[3, 255]),
        w(a, &[4, 0]),
        r(a, 0, &[0x60]),
        w(a, &[0, 0x64]),
        r(a, 0, &[0x64]),
        w(a, &[0, 0x64]),
        Wait(2_000),
        Error,
    ]);
    block_on(async {
        for expect in [Some(()), None] {
            assert_eq!(
                eego(&mut Bus(&mut wire), &mut delay, true, 100, 100, &[0.; 101]).await,
                expect
            );
        }
        wire.done();
    })
}

#[test]
fn paper_mono_power_before_panel_reset() {
    // PaperMono / PM1 + IOE1 sequence in the SDK power and input managers.
    block_on(async {
        let (mut wire, mut delay) = model([
            r(110, 5, &[1]),
            r(110, 24, &[0]),
            w(110, &[5, 0]),
            r(110, 73, &[128]),
            w(110, &[73, 1]),
            r(110, 73, &[1]),
            r(110, 6, &[16]),
            w(110, &[6, 0]),
            r(111, 0, &[0; 2]),
            w(111, &[35, 0]),
            w(111, &[27, 0, 0]),
            w(111, &[29, 0, 0]),
            r(111, 5, &[0; 2]),
            w(111, &[5, 0, 0]),
            r(111, 9, &[0; 2]),
            w(111, &[9, 1, 0]),
            r(111, 11, &[0; 2]),
            w(111, &[11, 0, 0]),
            r(111, 19, &[0; 2]),
            w(111, &[19, 0, 0]),
            r(111, 3, &[0; 2]),
            w(111, &[3, 180, 57]),
            r(111, 5, &[0; 2]),
            w(111, &[5, 0, 32]),
            Wait(10_000),
            r(111, 5, &[0, 32]),
            w(111, &[5, 4, 32]),
            Error,
        ]);
        let b = &mut Bus(&mut wire);
        assert_eq!(supply::paper(b, &mut delay).await, Some(111));
        assert!(supply::paper(b, &mut delay).await.is_none());
        wire.done();
    })
}

#[test]
fn set_clock_restarts_the_oscillator_after_a_failed_transfer() {
    // Rtc.cpp:220-284. Sunday is zero on PCF and bit zero on RX.
    block_on(async {
        let date = crust_drivers::sensors::Calendar {
            year: 2027,
            month: 12,
            day: 26,
            hour: 23,
            minute: 59,
            second: 46,
        };
        for (chip, start) in [(Clock::Pcf8563, 2), (Clock::Pcf85063, 4)] {
            let (mut wire, _) = model([
                w(81, &[start, 0x46, 0x59, 0x23, 0x26, 0, 0x12, 0x27]),
                Error,
            ]);
            let b = &mut Bus(&mut wire);
            chip.set(b, 81, date, 0).await.unwrap();
            assert!(chip.set(b, 81, date, 0).await.is_none());
            wire.done();
        }
        let (mut wire, _) = model([
            r(50, 0x1e, &[8]),
            w(50, &[0x1e, 0x48]),
            w(50, &[0x10, 0x46, 0x59, 0x23, 1, 0x26, 0x12, 0x27]),
            w(50, &[0x1e, 8]),
            w(50, &[0x1d, 0xbd]),
            r(50, 0x1e, &[8]),
            w(50, &[0x1e, 0x48]),
            Error,
            w(50, &[0x1e, 8]),
        ]);
        let b = &mut Bus(&mut wire);
        Clock::Rx8130.set(b, 50, date, 0).await.unwrap();
        assert!(Clock::Rx8130.set(b, 50, date, 0).await.is_none());
        wire.done();
    });
}

#[test]
fn usb_charging_hold_ends_on_disconnect_or_read_failure() {
    for s in [0x0a, 0x12] {
        assert_eq!(supply::charge_state(Some(s)), 3);
    }
    for s in [2, 0x1a] {
        assert_eq!(supply::charge_state(Some(s)), 2);
    }
    assert_eq!(supply::charge_state(Some(0x10)), 0);
    assert_eq!(supply::charge_state(None), 0);
}

struct Irq(VecDeque<bool>);
impl embedded_hal::digital::ErrorType for Irq {
    type Error = core::convert::Infallible;
}
impl embedded_hal::digital::InputPin for Irq {
    fn is_high(&mut self) -> Result<bool, Self::Error> {
        Ok(!self.is_low()?)
    }
    fn is_low(&mut self) -> Result<bool, Self::Error> {
        Ok(self.0.pop_front().expect("unexpected interrupt check"))
    }
}

#[test]
fn picco_bootloader_then_wake_drains_unrelated_reports() {
    use crust_drivers::peripherals::touch::tma_start;
    block_on(async {
        // InputManager.cpp:2298-2313,2356-2439. Two queued reports at
        // reset, an empty length and a contact before the wake reply.
        let mut info = vec![0; 51];
        info[0] = 51;
        info[2] = 31;
        info[4] = 2;
        info[50] = 4;
        let (mut bus, mut delay) = model([
            Wait(100_000),
            Receive(36, vec![0, 0]),
            Wait(100_000),
            Receive(36, vec![2, 0]),
            Receive(36, vec![2, 0]),
            w(36, &[1, 0]),
            Receive(36, vec![3, 0]),
            Receive(36, vec![3, 0, 255]),
            // CCITT-FALSE of 01 3B 00 00 is C720.
            w(36, &[4, 0, 11, 0, 64, 0, 1, 59, 0, 0, 32, 199, 23]),
            Receive(36, vec![0, 0]),
            w(36, &[5, 0, 0, 8]),
            Receive(36, vec![7, 0]),
            Receive(36, vec![7, 0, 1, 0, 0, 0, 0]),
            Wait(1_000),
            Receive(36, vec![5, 0]),
            Receive(36, vec![5, 0, 240, 0, 8]),
            w(36, &[4, 0, 5, 0, 47, 0, 2]),
            Receive(36, vec![51, 0]),
            Receive(36, info),
        ]);
        let mut pin = Irq([true, true, false, true, true, true, true, true].into());
        assert_eq!(
            tma_start(&mut Bus(&mut bus), &mut delay, &mut pin, 36, || 0).await,
            Some(4)
        );
        bus.done();
        assert!(pin.0.is_empty());
        let (mut bus, mut delay) = model([
            Error,
            Wait(120_000),
            Error,
            Wait(120_000),
            Error,
            Wait(120_000),
        ]);
        let mut pin = Irq([false].into());
        assert!(
            tma_start(&mut Bus(&mut bus), &mut delay, &mut pin, 36, || 0)
                .await
                .is_none()
        );
        bus.done();

        let (mut bus, mut delay) = model([
            w(36, &[1, 0]),
            Receive(36, vec![3, 0]),
            Receive(36, vec![3, 0, 247]),
            Error,
            Error,
        ]);
        let mut pin = Irq([false, true].into());
        assert_eq!(
            tma_start(&mut Bus(&mut bus), &mut delay, &mut pin, 36, || 0).await,
            Some(1)
        );
        bus.done();
    })
}

#[test]
fn a4_page_burst_and_status_retry() {
    use crust_drivers::peripherals::touch::{Controller, gsl_start};
    block_on(async {
        // InputManager.cpp:1966-1988,2046-2104. Two adjacent words
        // make one write. The gap and new page each end a burst.
        let a = 64;
        let reset = || {
            [
                w(a, &[224, 136]),
                Wait(20_000),
                w(a, &[128, 3]),
                Wait(5_000),
                w(a, &[228, 4]),
                Wait(5_000),
                w(a, &[224, 0]),
                Wait(20_000),
            ]
        };
        let clear = || {
            [
                w(a, &[224, 136]),
                Wait(20_000),
                w(a, &[228, 4]),
                Wait(10_000),
                w(a, &[188, 0, 0, 0, 0]),
                Wait(10_000),
            ]
        };
        let mut ops = vec![
            r(a, 240, &[0]),
            Wait(2_000),
            w(a, &[240, 18]),
            Wait(2_000),
            r(a, 240, &[18]),
        ];
        ops.extend(reset());
        ops.extend(clear());
        ops.extend(clear());
        ops.extend(reset());
        ops.extend(clear());
        ops.extend([
            w(a, &[240, 9]),
            w(a, &[0, 1, 2, 3, 4, 5, 6, 7, 8]),
            w(a, &[16, 10, 9, 8, 7]),
            w(a, &[240, 10]),
            w(a, &[224, 0]),
            Wait(10_000),
        ]);
        ops.extend(clear());
        ops.extend([w(a, &[224, 0]), Wait(10_000), Wait(30_000), Error]);
        ops.extend(clear());
        ops.extend([w(a, &[224, 0]), Wait(10_000), r(a, 176, &[90; 4])]);
        let fw = [
            240, 9, 0, 0, 0, 0, 1, 2, 3, 4, 4, 5, 6, 7, 8, 16, 10, 9, 8, 7, 240, 10, 0, 0, 0,
        ];
        let (mut wire, mut delay) = model(ops);
        gsl_start(&mut Bus(&mut wire), &mut delay, a, &fw)
            .await
            .unwrap();
        wire.done();
        let (mut wire, mut delay) =
            model([Error, Wait(2_000), w(a, &[240, 18]), Wait(2_000), Error]);
        assert!(
            gsl_start(&mut Bus(&mut wire), &mut delay, a, &fw)
                .await
                .is_none()
        );
        wire.done();

        // InputManager.cpp:2164-2232. The second record decides whether
        // a near-edge first point belongs to a real touch or to Home.
        let mut key = [0; 24];
        key[..12].copy_from_slice(&[2, 0, 0, 0, 15, 0, 51, 0, 32, 0, 160, 3]);
        let mut edge = key;
        edge[0] = 1;
        let (mut wire, _) = model([r(a, 128, &key), r(a, 128, &edge)]);
        let ctrl = Controller::Gslx680;
        let first = ctrl.poll(&mut Bus(&mut wire), a).await.unwrap();
        assert!(first.home && first.point.is_none());
        assert_eq!(
            ctrl.poll(&mut Bus(&mut wire), a).await.unwrap().point,
            Some([724, 539])
        );
        wire.done();
    })
}

#[test]
fn quiet_contact_and_interrupted_picco_lift() {
    use crust_drivers::peripherals::touch::*;
    block_on(async {
        // InputManager.cpp:2446-2489,2546-2555. Drop the edge echo and
        // ignore the first lift if the finger returns on a confirm read.
        let mut frame = vec![27, 0, 1, 0, 0, 2, 0];
        frame.extend([
            0, 1, 1, 0, 58, 0, 0, 0, 0, 0, 0, 2, 198, 0, 60, 0, 0, 0, 0, 0,
        ]);
        let mut ops = vec![
            Receive(36, vec![27, 0]),
            Receive(36, frame.clone()),
            Receive(36, vec![7, 0]),
            Receive(36, vec![7, 0, 1, 0, 0, 0, 0]),
            Wait(1_000),
            Receive(36, vec![27, 0]),
            Receive(36, frame),
        ];
        ops.extend([
            Receive(36, vec![7, 0]),
            Receive(36, vec![7, 0, 1, 0, 0, 0, 0]),
            Wait(1_000),
            Wait(1_000),
        ]);
        let (mut bus, mut delay) = model(ops);
        let mut pin = Irq([
            true, true, false, true, false, false, true, false, false, false,
        ]
        .into());
        let mut d = Gesture::default();
        let g = Geometry {
            min: [0, 0],
            max: [799, 479],
            swap: true,
            flip: [false, true],
        };
        for (now, flags) in [
            (0, DOWN | HELD | CANDIDATE),
            (500, LONG | HELD | CANDIDATE),
            (501, RELEASE | TAP),
        ] {
            d.scan(
                (Controller::Tma525, 36),
                &mut Bus(&mut bus),
                &mut delay,
                Some(&mut pin),
                &g,
                now,
            )
            .await;
            let event = d.take();
            assert_eq!(event.flags, flags);
            assert_eq!(event.start, [740. / 799., 197. / 479.]);
        }
        bus.done();
        assert!(pin.0.is_empty());
        // InputManager.cpp:1766-1798. Keep polling the active cover key
        // without IRQ. An unresponsive controller cannot latch Next.
        let (mut bus, mut delay) = model([r(21, 2, &[1, 0, 240, 3, 132]), Error, Error]);
        let mut pin = Irq([true].into());
        for (now, keys) in [(600, 32), (699, 32), (700, 0)] {
            assert_eq!(
                d.scan(
                    (Controller::Cst816, 21),
                    &mut Bus(&mut bus),
                    &mut delay,
                    Some(&mut pin),
                    &g,
                    now
                )
                .await,
                keys
            );
        }
        bus.done();
    })
}
