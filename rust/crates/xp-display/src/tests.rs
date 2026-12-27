#![allow(unsafe_code)]
use super::*;
use constants::*;

#[derive(Default)]
struct QuietBus(
    u32,
    u32,
    u32,
    u32,
    Option<std::vec::Vec<Wire>>,
    bool,
    bool,
    bool,
    bool,
    DelayedAssertion,
);

#[derive(Default)]
struct DelayedAssertion {
    delay: u32,
    elapsed: u32,
    late_waits: u32,
}
extern crate std;
#[derive(Debug, PartialEq)]
enum Wire {
    Command(u8),
    Data(u8),
    CommandData(u8, std::vec::Vec<u8>),
    Begin,
    Row(u16),
    Bytes(std::vec::Vec<u8>),
    End,
}
impl QuietBus {
    fn record(&mut self, event: Wire) {
        if let Some(trace) = self.4.as_mut() {
            trace.push(event);
        }
    }
}
impl Bus for QuietBus {
    fn cmd(&mut self, command: u8) {
        self.0 += 1;
        if self.5 {
            assert!(!self.6, "command {command:02x} while BUSY");
        }
        if command == 0x12 {
            self.6 = true;
            self.9.elapsed = 0;
        }
        if self.8 && command == 0x11 {
            self.6 = true;
            self.7 = true;
        }
        self.record(Wire::Command(command));
        self.1 += u32::from(command == 0x12 || command == 0x20);
    }
    fn data8(&mut self, value: u8) {
        self.record(Wire::Data(value));
        self.0 += 1;
    }
    fn data_span(&mut self, _: &[u8]) {
        self.0 += 1;
    }
    fn cmd_data(&mut self, command: u8, bytes: &[u8]) {
        if self.5 {
            assert!(!self.6, "command {command:02x} while BUSY");
        }
        if self.4.is_some() {
            self.record(Wire::CommandData(command, bytes.to_vec()));
        }
        self.0 += 1;
    }
    fn txn_begin(&mut self) {
        self.record(Wire::Begin);
        self.0 += 1;
    }
    fn txn_cmd(&mut self, _: u8) {
        self.0 += 1;
    }
    fn txn_data(&mut self, _: u8) {
        self.0 += 1;
    }
    fn txn_write(&mut self, data: &[u8]) {
        if self.4.is_some() {
            if self.5 {
                self.record(Wire::Bytes(data.to_vec()));
            } else {
                assert_eq!(data.len(), 99);
                let row = u16::from_le_bytes([data[0], data[1]]);
                assert!(data[2..].iter().all(|v| *v == (row ^ 0xa5) as u8));
                self.record(Wire::Row(row));
            }
        }
        self.2 += 1;
        self.0 += 1;
    }
    fn plane(&mut self, _: u8, _: &[u8], _: u16, _: RowOrder) -> Result<(), u32> {
        self.3 += 1;
        self.0 += 1;
        Ok(())
    }
    fn txn_end(&mut self) {
        self.record(Wire::End);
        self.0 += 1;
    }
    fn reset(&mut self, _: u16) {
        self.0 += 1;
    }
    fn reset_level(&mut self, _: u8) {
        self.0 += 1;
    }
    fn busy_level(&mut self) -> u8 {
        u8::from(!self.6 || self.9.elapsed < self.9.delay)
    }
    fn busy_wait(&mut self, kind: u32, _: u32) {
        if self.6 && self.9.elapsed < self.9.delay {
            assert_eq!(kind, 2);
            self.9.elapsed = self.9.delay;
            self.9.late_waits += 1;
        }
        self.6 = false;
        self.0 += 1;
    }
    fn refresh_wait(&mut self, _: u32) {
        assert!(!self.6 || self.9.elapsed >= self.9.delay);
        self.6 = self.7;
        self.0 += 1;
    }
    fn delay_ms(&mut self, ms: u32) {
        self.9.elapsed += ms;
        self.0 += 1;
    }
    fn delay_us(&mut self, _: u32) {
        self.0 += 1;
    }
    fn clock_ms(&mut self) -> u32 {
        self.9.elapsed
    }
    fn probe(&mut self, _: u32, _: u32) -> u32 {
        0
    }
}

#[test]
fn short_frames_are_rejected_before_io() {
    let mut panel = unsafe { Uc8253::new(16, 2, core::ptr::null()).unwrap() };
    let mut bus = QuietBus::default();
    for operation in [
        OP_DISPLAY,
        OP_DISPLAY_START,
        OP_DISPLAY_WINDOW,
        OP_GRAY_BASE,
        OP_GRAY_LSB,
    ] {
        assert_eq!(
            panel.execute(
                &mut bus,
                Request {
                    operation,
                    data: Some(&[0; 3]),
                    ..Request::default()
                }
            ),
            Err(INVALID)
        );
    }
    assert_eq!(bus.0, 0);
}

#[test]
fn short_strip_is_rejected_before_window_selection() {
    let mut panel = unsafe { Uc8253::new(16, 2, core::ptr::null()).unwrap() };
    let mut bus = QuietBus::default();
    assert_eq!(
        panel.execute(
            &mut bus,
            Request {
                operation: OP_GRAY_STRIP,
                height: 2,
                data: Some(&[0; 3]),
                ..Request::default()
            }
        ),
        Err(INVALID)
    );
    assert_eq!(bus.0, 0);
}

#[test]
fn invalid_geometry_and_lut_pointers_are_rejected() {
    assert!(unsafe { Uc8253::new(15, 2, core::ptr::null()) }.is_err());
    assert!(unsafe { Uc8253::new(16, 0, core::ptr::null()) }.is_err());
    let mut config = default_config();
    config.banks[0][0] = core::ptr::null();
    assert!(unsafe { Uc8253::new(16, 2, &config) }.is_err());
}

#[test]
fn invalid_modes_do_not_start_a_waveform() {
    let mut panel = unsafe { Uc8253::new(16, 2, core::ptr::null()).unwrap() };
    let mut bus = QuietBus::default();
    for operation in [OP_DISPLAY, OP_GRAY_BEGIN, OP_GRAY_STRIP] {
        assert_eq!(
            panel.execute(
                &mut bus,
                Request {
                    operation,
                    mode: 99,
                    data: Some(&[0; 4]),
                    ..Request::default()
                }
            ),
            Err(INVALID)
        );
    }
    assert_eq!(bus.0, 0);
}

struct FailingSource {
    calls: usize,
    fail: usize,
    short: bool,
}
impl frame::Source for FailingSource {
    fn rows(&self) -> u16 {
        1
    }
    fn paint(&mut self, _: u16, _: u16) -> Result<&[u8], u32> {
        self.calls += 1;
        if self.calls == self.fail {
            return Err(INVALID);
        }
        Ok(if self.short { &[0x12] } else { &[0x12, 0x34] })
    }
}
#[test]
fn failed_source_never_activates_partial_x3_ram() {
    for (fail, short) in [(1, false), (3, false), (8, false), (99, true)] {
        let mut panel = unsafe { Uc8253::new(16, 8, core::ptr::null()).unwrap() };
        let mut bus = QuietBus::default();
        let mut source = FailingSource {
            calls: 0,
            fail,
            short,
        };
        let result = panel.execute_source(
            &mut bus,
            Request {
                operation: OP_DISPLAY,
                data: Some(&[0; 16]),
                ..Request::default()
            },
            Some(&mut source),
        );
        assert_eq!(result, Err(INVALID));
        assert_eq!(bus.1, 0);
    }
}
#[cfg(feature = "ssd1677")]
#[test]
fn failed_source_never_activates_partial_x4_ram() {
    for (fail, short) in [(1, false), (3, false), (8, false), (99, true)] {
        let mut panel = ssd1677::Ssd1677::new(16, 8, 0, 0).unwrap();
        let mut bus = QuietBus::default();
        let mut source = FailingSource {
            calls: 0,
            fail,
            short,
        };
        let mut frame = frame::Frame::streamed(&mut source).unwrap();
        let result = panel.display_frame(
            &mut bus,
            &mut frame,
            None,
            ssd1677::Refresh::Full,
            false,
            false,
        );
        assert_eq!(result, Err(INVALID));
        assert_eq!(bus.1, 0);
    }
}

#[test]
fn x3_gray_upload_does_not_cross_the_bus_once_per_row() {
    let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
    let mut bus = QuietBus::default();
    let data = [0xa5; 99 * 528];
    assert!(panel
        .execute(
            &mut bus,
            Request {
                operation: OP_GRAY_LSB,
                data: Some(&data),
                ..Request::default()
            }
        )
        .is_ok());
    assert_eq!(bus.2, 0, "whole-plane upload must bypass per-row bus calls");
    assert_eq!(bus.3, 1);
}

#[test]
fn resident_cleanup_preserves_both_complete_data_frames_and_closes_partial_writes() {
    struct Rows {
        band: [u8; 7920],
        fail_at: Option<u16>,
    }
    impl frame::Source for Rows {
        fn rows(&self) -> u16 {
            80
        }
        fn paint(&mut self, y: u16, rows: u16) -> Result<&[u8], u32> {
            if Some(y) == self.fail_at {
                return Err(INVALID);
            }
            let out = &mut self.band[..usize::from(rows) * 99];
            for (i, row) in out.chunks_exact_mut(99).enumerate() {
                let n = y + i as u16;
                row.fill((n ^ 0xa5) as u8);
                row[..2].copy_from_slice(&n.to_le_bytes());
            }
            Ok(out)
        }
    }
    for fail_at in [None, Some(480), Some(400)] {
        let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
        let mut bus = QuietBus::default();
        bus.4 = Some(std::vec::Vec::new());
        let mut rows = Rows {
            band: [0; 7920],
            fail_at,
        };
        let result = panel.execute_source(
            &mut bus,
            Request {
                operation: OP_GRAY_CLEANUP,
                flags: FLAG_RESIDENT_SOURCE,
                ..Request::default()
            },
            Some(&mut rows),
        );
        let mut expected = std::vec::Vec::new();
        match fail_at {
            None => {
                assert!(result.is_ok());
                for cmd in [0x13, 0x10] {
                    expected.extend([Wire::Command(cmd), Wire::Begin]);
                    expected.extend((0..528).rev().map(Wire::Row));
                    expected.extend([Wire::End, Wire::Command(0x11)]);
                }
            }
            Some(480) => assert_eq!(result, Err(INVALID)),
            Some(_) => {
                assert_eq!(result, Err(INVALID));
                expected.extend([Wire::Command(0x13), Wire::Begin]);
                expected.extend((480..528).rev().map(Wire::Row));
                expected.push(Wire::End);
            }
        }
        assert_eq!(bus.4.unwrap(), expected);
    }
    let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
    let mut bus = QuietBus::default();
    let mut rows = Rows {
        band: [0; 7920],
        fail_at: None,
    };
    for direct in [false, true] {
        if direct {
            panel
                .execute(
                    &mut bus,
                    Request {
                        operation: OP_GRAY_BEGIN,
                        mode: 2,
                        ..Request::default()
                    },
                )
                .unwrap();
        }
        for (operation, command) in [(OP_GRAY_LSB, 0x10), (OP_GRAY_MSB, 0x13)] {
            bus.4 = Some(std::vec::Vec::new());
            panel
                .execute_source(
                    &mut bus,
                    Request {
                        operation,
                        flags: FLAG_RESIDENT_SOURCE,
                        ..Request::default()
                    },
                    Some(&mut rows),
                )
                .unwrap();
            let mut expected = std::vec::Vec::new();
            if direct {
                expected.extend([
                    Wire::Command(0x91),
                    Wire::CommandData(0x90, std::vec![0, 0, 3, 23, 0, 0, 2, 15, 1]),
                ]);
            }
            expected.extend([Wire::Command(command), Wire::Begin]);
            expected.extend((0..528).rev().map(Wire::Row));
            expected.extend([Wire::End, Wire::Command(if direct { 0x92 } else { 0x11 })]);
            assert_eq!(bus.4.take().unwrap(), expected);
        }
    }
}

#[test]
fn home_window_requires_the_previous_successful_home_frame() {
    struct Pattern([u8; 7920]);
    impl frame::Source for Pattern {
        fn rows(&self) -> u16 {
            80
        }
        fn paint(&mut self, _y: u16, rows: u16) -> Result<&[u8], u32> {
            Ok(&self.0[..usize::from(rows) * 99])
        }
    }
    let mut source = Pattern(core::array::from_fn(|i| (i % 99) as u8));
    let mut bus = QuietBus::default();
    let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
    let mut paint = |previous, current, end, busy, expect| {
        bus.6 = busy;
        bus.4 = Some(std::vec::Vec::new());
        bus.5 = true;
        panel
            .execute_home_source(
                &mut bus,
                Request {
                    operation: OP_DISPLAY,
                    mode: 2,
                    flags: FLAG_RESIDENT_SOURCE,
                    ..Request::default()
                },
                Some(&mut source),
                Some(HomeUpdate {
                    previous,
                    current,
                    first: 5,
                    end,
                }),
            )
            .unwrap();
        let trace = bus.4.take().unwrap();
        let windows = trace
            .iter()
            .filter(|w| matches!(w, Wire::CommandData(0x90, _)))
            .count();
        assert_eq!(windows, if expect { 4 } else { 0 });
        if expect {
            assert_eq!(trace.last(), Some(&Wire::Command(0x92)));
            let rows: std::vec::Vec<_> = trace
                .iter()
                .filter_map(|w| match w {
                    Wire::Bytes(b) => Some(b),
                    _ => None,
                })
                .collect();
            assert_eq!(rows.len(), 1056);
            assert!(rows.iter().all(|b| b.as_slice() == [5, 6, 7]));
            assert_eq!(
                trace
                    .iter()
                    .filter(|w| matches!(w, Wire::Command(0x12)))
                    .count(),
                1
            );
        }
    };
    paint(0, 1, 8, false, false);
    paint(1, 2, 8, false, true);
    paint(1, 3, 8, false, false);
    paint(3, 4, 99, false, false);
    paint(4, 5, 8, false, true);
    paint(5, 6, 8, true, false);
    paint(6, 7, 8, false, true);
}

#[test]
fn uc8253_gray_reader_invalidates_menu_window_until_mono_finish() {
    struct Rows([u8; 7920]);
    impl frame::Source for Rows {
        fn rows(&self) -> u16 {
            80
        }
        fn paint(&mut self, _: u16, n: u16) -> Result<&[u8], u32> {
            Ok(&self.0[..usize::from(n) * 99])
        }
    }
    let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
    let mut rows = Rows([0; 7920]);
    let mut bus = QuietBus::default();
    bus.5 = true;
    panel.begin(&mut bus);
    let mut send = |bus: &mut QuietBus, operation, previous, current| {
        bus.4 = Some(std::vec::Vec::new());
        panel
            .execute_home_source(
                bus,
                Request {
                    operation,
                    mode: if operation == OP_GRAY_BEGIN { 0 } else { 2 },
                    arg: 2,
                    flags: FLAG_RESIDENT_SOURCE,
                    ..Request::default()
                },
                Some(&mut rows),
                Some(HomeUpdate {
                    previous,
                    current,
                    first: 5,
                    end: 8,
                }),
            )
            .unwrap();
        bus.4
            .take()
            .unwrap()
            .iter()
            .filter_map(|w| match w {
                Wire::Bytes(b) => Some(b.len()),
                _ => None,
            })
            .sum::<usize>()
    };
    send(&mut bus, OP_DISPLAY, 0, 1);
    send(&mut bus, OP_DISPLAY, 1, 2);
    assert_eq!(send(&mut bus, OP_DISPLAY, 2, 3), 2 * 3 * 528);
    let before = bus.1;
    for op in [
        OP_GRAY_BEGIN,
        OP_GRAY_LSB,
        OP_GRAY_MSB,
        OP_GRAY_DISPLAY,
        OP_GRAY_CLEANUP,
    ] {
        send(&mut bus, op, 2, 3);
    }
    assert_eq!(bus.1 - before, 2);
    // A late assertion beyond the normal poll requires the two-phase wait.
    bus.9.delay = 85;
    assert_eq!(send(&mut bus, OP_DISPLAY_START, 3, 4), 52272);
    assert_eq!(bus.9.late_waits, 1);
    assert_eq!(send(&mut bus, OP_DISPLAY_FINISH, 3, 4), 52272);
    bus.9.delay = 17;
    assert_eq!(send(&mut bus, OP_DISPLAY_START, 4, 5), 3 * 528);
    assert!(bus.6);
    assert_eq!(bus.9.elapsed, 17);
    assert_eq!(send(&mut bus, OP_DISPLAY_FINISH, 4, 5), 3 * 528);
    assert!(!bus.6);

    // A query forgets the provisional generation, but sleep still has to wait.
    assert_eq!(send(&mut bus, OP_DISPLAY_START, 5, 6), 3 * 528);
    send(&mut bus, OP_QUERY, 5, 6);
    assert!(bus.6);
    send(&mut bus, OP_SLEEP, 5, 6);
    assert!(!bus.6);
    assert_eq!(send(&mut bus, OP_DISPLAY_FINISH, 5, 6), 0);
}

#[test]
fn deferred_window_commits_after_matching_finish_and_mono_cleanup() {
    let mut panel = unsafe { Uc8253::new(792, 528, core::ptr::null()).unwrap() };
    check_deferred_window(|bus, source, operation, update| {
        panel.execute_home_source(
            bus,
            Request {
                operation,
                mode: 2,
                flags: FLAG_RESIDENT_SOURCE,
                ..Request::default()
            },
            Some(source),
            Some(update),
        )
    });
}

#[cfg(feature = "uc8279-x3")]
#[test]
fn uc8279_x3_deferred_window_requires_matching_finish_and_cleanup() {
    let mut panel = ultrachip::x3::Uc8279X3::new(792, 528);
    check_deferred_window(|bus, source, operation, update| {
        if operation == OP_QUERY {
            panel.interrupt(bus, operation)?;
            return Ok(RESULT_COMMITTED);
        }
        panel.update_source(bus, source, operation, 2, update)
    });
}

fn check_deferred_window(
    mut execute: impl FnMut(&mut QuietBus, &mut dyn frame::Source, u32, HomeUpdate) -> Result<u32, u32>,
) {
    struct Bands {
        bytes: [u8; 7920],
        fail: bool,
    }
    impl frame::Source for Bands {
        fn rows(&self) -> u16 {
            80
        }
        fn paint(&mut self, _: u16, rows: u16) -> Result<&[u8], u32> {
            if self.fail {
                return Err(INVALID);
            }
            Ok(&self.bytes[..usize::from(rows) * 99])
        }
    }
    let mut source = Bands {
        bytes: [255; 7920],
        fail: false,
    };
    let mut bus = QuietBus::default();
    bus.5 = true;
    let stuck = core::cell::Cell::new(false);
    let mut submit = |op, previous, current, fail| {
        bus.4 = Some(std::vec::Vec::new());
        bus.7 = stuck.get();
        source.fail = fail;
        let result = execute(
            &mut bus,
            &mut source,
            op,
            HomeUpdate {
                previous,
                current,
                first: 5,
                end: 8,
            },
        );
        result.map(|_| {
            bus.4
                .take()
                .unwrap()
                .iter()
                .filter(|event| matches!(event, Wire::CommandData(0x90, data) if data[1] == 40))
                .count()
        })
    };
    assert_eq!(submit(OP_DISPLAY, 0, 1, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 1, 2, false), Ok(1));
    assert_eq!(submit(OP_DISPLAY_FINISH, 1, 2, false), Ok(1));
    assert_eq!(submit(OP_GRAY_CLEANUP, 1, 2, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 2, 3, false), Ok(1));

    // A second press supersedes the unfinished transfer, even with its generation.
    assert_eq!(submit(OP_DISPLAY_START, 3, 4, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_FINISH, 3, 4, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 4, 5, false), Ok(1));
    assert_eq!(submit(OP_DISPLAY_FINISH, 4, 5, true), Err(INVALID));
    assert_eq!(submit(OP_DISPLAY_START, 5, 6, false), Ok(0));

    assert_eq!(submit(OP_QUERY, 5, 6, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_FINISH, 5, 6, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 6, 7, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_FINISH, 6, 8, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 8, 9, false), Ok(0));

    assert_eq!(submit(OP_DISPLAY_FINISH, 8, 9, false), Ok(0));
    assert_eq!(submit(OP_GRAY_CLEANUP, 8, 10, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_START, 10, 11, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_FINISH, 10, 11, false), Ok(0));
    assert_eq!(submit(OP_GRAY_CLEANUP, 10, 11, true), Err(INVALID));
    assert_eq!(submit(OP_DISPLAY, 11, 12, false), Ok(0));

    assert_eq!(submit(OP_DISPLAY_START, 12, 13, false), Ok(1));
    stuck.set(true);
    assert_eq!(submit(OP_DISPLAY_FINISH, 12, 13, false), Err(INVALID));
    assert_eq!(submit(OP_DISPLAY_START, 13, 14, false), Err(INVALID));
    stuck.set(false);
    assert_eq!(submit(OP_DISPLAY_START, 14, 15, false), Ok(0));
    assert_eq!(submit(OP_DISPLAY_FINISH, 14, 15, false), Ok(0));
}

#[cfg(feature = "uc8279-x3")]
#[test]
fn uc8279_x3_restores_full_address_after_data_stop_timeout() {
    struct Rows([u8; 7920]);
    impl frame::Source for Rows {
        fn rows(&self) -> u16 {
            80
        }
        fn paint(&mut self, _: u16, n: u16) -> Result<&[u8], u32> {
            Ok(&self.0[..usize::from(n) * 99])
        }
    }
    let mut panel = ultrachip::x3::Uc8279X3::new(792, 528);
    let mut rows = Rows([0; 7920]);
    let mut bus = QuietBus::default();
    bus.5 = true;
    let mut send = |bus: &mut QuietBus, op, previous, current| {
        panel.update_source(
            bus,
            &mut rows,
            op,
            2,
            HomeUpdate {
                previous,
                current,
                first: 5,
                end: 8,
            },
        )
    };
    send(&mut bus, OP_DISPLAY, 0, 1).unwrap();
    bus.4 = Some(std::vec::Vec::new());
    send(&mut bus, OP_DISPLAY, 1, 2).unwrap();
    let trace = bus.4.take().unwrap();
    let commands: std::vec::Vec<_> = trace
        .iter()
        .filter_map(|event| match event {
            Wire::Command(c) | Wire::CommandData(c, _) => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(&commands[..6], &[0x91, 0x90, 0x13, 0x11, 0x90, 0x50]);
    assert!(commands.ends_with(&[0x12, 0x50, 0x90, 0x10, 0x11, 0x90, 0x92]));
    assert_eq!(
        trace
            .windows(2)
            .filter(|pair| matches!(pair, [Wire::Command(0x50), Wire::Data(0xd7)]))
            .count(),
        2
    );
    assert_eq!(
        trace
            .iter()
            .filter(|event| matches!(event, Wire::Bytes(row) if row.len() == 3))
            .count(),
        1056
    );
    send(&mut bus, OP_DISPLAY_START, 2, 3).unwrap();
    // Hold BUSY after the old plane's Data Stop, then release it on retry.
    bus.8 = true;
    assert_eq!(send(&mut bus, OP_DISPLAY_FINISH, 2, 3), Err(INVALID));
    bus.4 = Some(std::vec::Vec::new());
    assert_eq!(send(&mut bus, OP_DISPLAY_START, 3, 4), Err(INVALID));
    assert!(bus.4.as_ref().unwrap().is_empty());
    bus.7 = false;
    bus.8 = false;
    send(&mut bus, OP_DISPLAY, 3, 4).unwrap();
    let trace = bus.4.unwrap();
    assert!(
        matches!(trace.first(), Some(Wire::CommandData(0x90, b)) if b == &[0,0,3,23,0,0,2,15,1])
    );
    assert_eq!(
        trace
            .iter()
            .filter(|w| matches!(w, Wire::Bytes(b) if b.len() == 99))
            .count(),
        1056
    );
}

#[cfg(feature = "ssd1677-resident")]
#[test]
fn x4_band_replay_holds_select_across_each_native_plane() {
    struct Band {
        bytes: [u8; 3700],
        calls: usize,
    }
    impl frame::Source for Band {
        fn rows(&self) -> u16 {
            37
        }
        fn paint(&mut self, y: u16, rows: u16) -> Result<&[u8], u32> {
            self.calls += 1;
            let bytes = &mut self.bytes[..usize::from(rows) * 100];
            for (i, b) in bytes.iter_mut().enumerate() {
                *b = (usize::from(y) * 100 + i) as u8;
            }
            Ok(bytes)
        }
    }
    let mut panel = ssd1677::Ssd1677::new(800, 480, SSD1677_X4, 0).unwrap();
    let mut bus = QuietBus::default();
    panel.begin(&mut bus);
    bus.4 = Some(std::vec::Vec::new());
    bus.5 = true;
    let mut band = Band {
        bytes: [0; 3700],
        calls: 0,
    };
    let mut frame = frame::Frame::streamed(&mut band).unwrap();
    frame.set_resident();
    panel
        .display_frame(
            &mut bus,
            &mut frame,
            None,
            ssd1677::Refresh::Fast,
            false,
            false,
        )
        .unwrap();
    panel.begin_gray(&mut bus, &[], 1, ssd1677::Refresh::Fast, false);
    panel
        .resident_gray_plane(&mut bus, &mut frame, false)
        .unwrap();
    panel
        .resident_gray_plane(&mut bus, &mut frame, true)
        .unwrap();
    let mut planes = 0;
    let mut bytes = 0;
    let mut selected = false;
    for event in bus.4.unwrap() {
        match event {
            Wire::Begin => {
                assert!(!selected);
                selected = true;
                bytes = 0;
            }
            Wire::Bytes(chunk) => {
                assert!(selected);
                for b in chunk {
                    let pixel = bytes as u8;
                    assert_eq!(b, if planes >= 4 { !pixel } else { pixel });
                    bytes += 1;
                }
            }
            Wire::End => {
                assert!(selected);
                assert_eq!(bytes, 48000);
                selected = false;
                planes += 1;
            }
            _ => assert!(!selected),
        }
    }
    assert!(!selected);
    assert_eq!(planes, 6);
    assert_eq!(band.calls, 6 * 13);
}

#[cfg(all(feature = "ssd1677-resident", feature = "uc8279-x4"))]
#[test]
fn x4_prepared_sleep_planes_match_mask_transfers() {
    use ultrachip::x4::{bands::Bands, Config, Image, Pixels};
    for reverse in [0, 1] {
        let config = Config {
            psr0: 0,
            psr1: 0,
            pfs: 0,
            pll: 0,
            booster: [0; 4],
            gate_scan: 0,
            ccset: 0,
            temp_full: 0,
            temp_fast: 0,
            cdi_active: 0,
            cdi_idle: 0,
            cdi_fast: 0,
            power_save: 0,
            controller_height: 600,
            gate_offset: 120,
            psram: 0,
            classic: 0,
            row_reverse: reverse,
            mirror: reverse,
        };
        for combined in [false, true] {
            let record = |cached: bool| {
                let mut scratch = [0; 8000];
                let mut bus = QuietBus::default();
                bus.4 = Some(std::vec::Vec::new());
                bus.5 = true;
                let prepared = cached && combined;
                let mut counts = std::vec::Vec::new();
                // Reuse the same page under partial coverage. The high mask
                // differs from the absolute high plane on every row.
                let mut bitmap = std::vec![0;48000];
                for (i, b) in bitmap.iter_mut().enumerate() {
                    *b = i as u8;
                }
                let passes = &[
                    (0x13, Pixels::Current, 0),
                    (0x10, Pixels::Current, 0),
                    (0x10, Pixels::LsbOverBase, 1),
                    (0x13, Pixels::MsbOverBase, 2),
                    (0x10, Pixels::GrayBaseline, 0),
                    (0x13, Pixels::GrayBaseline, 0),
                ];
                let direct = &[(0x10, Pixels::Lsb, 1), (0x13, Pixels::Msb, 2)];
                for &(cmd, pixels, index) in if combined { &passes[..] } else { &direct[..] } {
                    for b in &mut bitmap {
                        *b = (*b & 0xf) | [0x10, 0x50, 0x30][index];
                    }
                    let mut source = Bands {
                        scratch: &mut scratch,
                        prepared,
                        paint: |plane, dest: &mut [u8], y: u16, rows: u16| {
                            let start = y as usize * 100;
                            let len = rows as usize * 100;
                            if cached {
                                dest[..len].copy_from_slice(&bitmap[start..start + len]);
                                if prepared && rows == 40 && y == 0 {
                                    dest[len..len + 4].copy_from_slice(&96000u32.to_ne_bytes());
                                }
                            } else {
                                for (i, b) in dest.iter_mut().enumerate() {
                                    let page = ((start + i) as u8) & 15;
                                    *b = match plane {
                                        None | Some(0) => page | 0x10,
                                        Some(1) if combined => 0x40,
                                        Some(2) if combined => 0x60,
                                        Some(1) => page | 0x50,
                                        Some(2) => page | 0x30,
                                        _ => return Err(INVALID),
                                    }
                                }
                            }
                            Ok(())
                        },
                    };
                    let n = source
                        .send(&mut bus, cmd, &config, pixels, index != 0)
                        .unwrap();
                    if index == 2 {
                        counts.push(n);
                    }
                }
                (bus.4.unwrap(), counts)
            };
            let expected = record(false);
            assert_eq!(record(true), expected);
            assert_eq!(expected.1, [if combined { 96000 } else { 192000 }]);
        }
    }
}
