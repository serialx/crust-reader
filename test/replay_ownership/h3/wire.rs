//! Capture the controller's Bus calls and interleaved Source loans in one stream.
//! Each cmd/data/span/cmd_data is a distinct CS interval (EpdBus.cpp:282-312).
//! A transaction keeps CS low across writes. This observes requests to the SDK.
use xp_display::constants::*;
use xp_display::frame::Source;
use xp_display::ultrachip::{x3::Uc8279X3, x4::Kind};
use xp_display::{Bus, HomeUpdate, Request, RowOrder, Uc8253};

mod x4;

fn main() {
    uc8253();
    let mut panel = Uc8279X3::new(792, 528);
    x3("uc8279d", |bus, rows, op, mode, update| {
        if op == OP_QUERY {
            panel.interrupt(bus, op)?;
            return Ok(RESULT_COMMITTED);
        }
        panel.update_source(bus, rows, op, mode, update)
    });
    x4::ultra("uc8179", Kind::Uc8179);
    x4::ultra("uc8279", Kind::Uc8279);
    x4::ssd1677(false);
    x4::ssd1677(true);
}

#[derive(Default)]
struct Wire {
    selected: bool,
    scanning: bool,
    stuck: bool,
    assertion_ms: u32,
    elapsed: u32,
}

impl Wire {
    fn step(&self, panel: &str, name: &str) {
        assert!(!self.selected, "open CS before {panel}/{name}");
        println!("@{panel}/{name}");
    }

    fn settle(&mut self) {
        if self.scanning {
            self.elapsed = self.elapsed.max(self.assertion_ms);
            self.scanning = self.stuck;
            println!("busy-after-wait {}", self.scanning);
        }
    }
}

impl Bus for Wire {
    fn cmd(&mut self, cmd: u8) {
        assert!(!self.selected);
        assert!(!self.scanning, "command {cmd:02x} before BUSY release");
        println!("cmd {cmd:02x}");
        if cmd == 0x12 {
            self.scanning = true;
            self.elapsed = 0;
        }
    }
    fn data8(&mut self, byte: u8) {
        println!("data {byte:02x}");
    }
    fn data_span(&mut self, bytes: &[u8]) {
        println!("span {} {bytes:02x?}", bytes.len());
    }
    fn cmd_data(&mut self, cmd: u8, bytes: &[u8]) {
        assert!(!self.selected && !self.scanning);
        println!("combined {cmd:02x} {} {bytes:02x?}", bytes.len());
    }
    fn txn_begin(&mut self) {
        assert!(!self.selected);
        self.selected = true;
        println!("select");
    }
    fn txn_cmd(&mut self, cmd: u8) {
        assert!(self.selected);
        println!("txn-cmd {cmd:02x}");
    }
    fn txn_data(&mut self, byte: u8) {
        assert!(self.selected);
        println!("txn-data {byte:02x}");
    }
    fn txn_write(&mut self, bytes: &[u8]) {
        assert!(self.selected);
        println!("write {} {bytes:02x?}", bytes.len());
    }
    fn txn_end(&mut self) {
        assert!(self.selected);
        self.selected = false;
        println!("release");
    }
    fn reverse_band(&mut self, data: &[u8]) -> Result<(), u32> {
        // Include even the zero-byte drain, invisible in the pixel stream.
        println!("reverse {}", data.len());
        for row in data.rchunks_exact(99) {
            self.txn_write(row);
        }
        Ok(())
    }
    fn reverse_columns(&mut self, data: &[u8], first: u8, end: u8) -> Result<(), u32> {
        println!("columns {first} {end} {}", data.len());
        for row in data.rchunks_exact(99) {
            self.txn_write(&row[usize::from(first)..usize::from(end)]);
        }
        Ok(())
    }
    fn plane(&mut self, _: u8, _: &[u8], _: u16, _: RowOrder) -> Result<(), u32> {
        panic!("unexpected buffered plane");
    }
    fn reset(&mut self, n: u16) {
        println!("reset {n}");
    }
    fn reset_level(&mut self, level: u8) {
        println!("reset-level {level}");
    }
    fn busy_level(&mut self) -> u8 {
        let level = u8::from(!self.scanning || self.elapsed < self.assertion_ms);
        println!("level {level}");
        level
    }
    fn busy_wait(&mut self, polarity: u32, tag: u32) {
        println!("wait {polarity} {tag}");
        self.settle();
    }
    fn refresh_wait(&mut self, tag: u32) {
        println!("refresh-wait {tag}");
        if self.scanning {
            assert!(self.elapsed >= self.assertion_ms, "missed BUSY assertion");
        }
        self.settle();
    }
    fn delay_ms(&mut self, n: u32) {
        println!("ms {n}");
        self.elapsed += n;
    }
    fn delay_us(&mut self, n: u32) {
        println!("us {n}");
    }
    fn clock_ms(&mut self) -> u32 {
        println!("clock {}", self.elapsed);
        self.elapsed
    }
    fn probe(&mut self, kind: u32, arg: u32) -> u32 {
        println!("probe {kind} {arg}");
        0
    }
}

// Stable across reads and generation changes. Distinguish adjacent columns,
// rows (including y + 256) and gray planes with the same fixture.
struct Rows {
    scratch: [u8; 8000],
    stride: u16,
    salt: u8,
    fail_at: Option<u16>,
}

impl Rows {
    fn new(stride: u16) -> Self {
        Self {
            scratch: [0; 8000],
            stride,
            salt: 0,
            fail_at: None,
        }
    }
}

impl Source for Rows {
    fn rows(&self) -> u16 {
        80
    }
    fn paint(&mut self, y: u16, n: u16) -> Result<&[u8], u32> {
        if self.fail_at == Some(y) {
            self.fail_at = None;
            println!("refused {y} {n}");
            return Err(INVALID);
        }
        let bytes = &mut self.scratch[..usize::from(n * self.stride)];
        for (i, b) in bytes.iter_mut().enumerate() {
            let offset = u32::from(y) * u32::from(self.stride) + i as u32;
            *b = (offset ^ (offset >> 8)) as u8 ^ self.salt;
        }
        println!("paint {y} {n} {bytes:02x?}");
        Ok(bytes)
    }
}

fn x3(
    panel: &str,
    mut execute: impl FnMut(&mut Wire, &mut Rows, u32, u32, HomeUpdate) -> Result<u32, u32>,
) {
    let mut bus = Wire::default();
    let mut rows = Rows::new(99);
    let mut run = |name, op, previous, current, width: u16, fail_at, stuck| {
        bus.step(panel, name);
        rows.fail_at = fail_at;
        bus.stuck = stuck;
        if op == OP_DISPLAY_START {
            bus.assertion_ms = match name {
                "late" => 85,
                "start" => 17,
                _ => 0,
            };
        }
        let update = HomeUpdate {
            previous,
            current,
            first: 5,
            end: 5 + width,
        };
        let mode = if name == "half" { 1 } else { 2 };
        let result = execute(&mut bus, &mut rows, op, mode, update);
        println!("result {result:?}");
        let expected = if fail_at.is_some() || stuck {
            Err(INVALID)
        } else if op == OP_DISPLAY_START {
            Ok(RESULT_COMMITTED | RESULT_ASYNC)
        } else {
            Ok(RESULT_COMMITTED)
        };
        assert_eq!(result, expected, "{panel}/{name}");
        assert!(!bus.selected && rows.fail_at.is_none());
    };
    // Probe generation through the next eligible upload. Each row gives the step,
    // operation, previous and current tokens, byte columns, failed y and stuck BUSY.
    run("cold", OP_DISPLAY, 0, 1, 3, None, false);
    run("start", OP_DISPLAY_START, 1, 2, 80, None, false);
    run("finish", OP_DISPLAY_FINISH, 1, 2, 80, None, false);
    run("cleanup", OP_GRAY_CLEANUP, 1, 2, 80, None, false);
    run("matched", OP_DISPLAY, 2, 3, 3, None, false);
    run("wide", OP_DISPLAY, 3, 4, 81, None, false);
    run("half", OP_DISPLAY, 4, 5, 3, None, false);
    run("replace", OP_DISPLAY_START, 5, 6, 3, None, false);
    run("mismatch", OP_DISPLAY_FINISH, 5, 7, 3, None, false);
    run("after-mismatch", OP_DISPLAY, 6, 8, 3, None, false);
    run("pending", OP_DISPLAY_START, 8, 9, 3, None, false);
    run("interrupted", OP_DISPLAY_START, 9, 10, 3, None, false);
    run("old-refused", OP_DISPLAY_FINISH, 9, 10, 3, Some(400), false);
    run("after-refusal", OP_DISPLAY, 10, 11, 3, None, false);
    run("new-refused", OP_DISPLAY_START, 11, 12, 3, Some(480), false);
    run("after-new-refusal", OP_DISPLAY, 12, 13, 3, None, false);
    if panel == "uc8253" {
        run("late", OP_DISPLAY_START, 13, 14, 3, None, false);
        run("after-late", OP_DISPLAY_FINISH, 13, 14, 3, None, false);
    } else {
        run("fast", OP_DISPLAY, 13, 14, 3, None, false);
    }
    run("before-query", OP_DISPLAY_START, 14, 21, 3, None, false);
    run("query", OP_QUERY, 14, 21, 3, None, false);
    run("queried-finish", OP_DISPLAY_FINISH, 14, 21, 3, None, false);
    run("after-query", OP_DISPLAY_START, 21, 22, 3, None, false);
    run("committed", OP_DISPLAY_FINISH, 21, 22, 3, None, false);
    run(
        "cleanup-refused",
        OP_GRAY_CLEANUP,
        21,
        22,
        3,
        Some(480),
        false,
    );
    run("after-cleanup-refusal", OP_DISPLAY, 22, 14, 3, None, false);
    run("before-stall", OP_DISPLAY_START, 14, 15, 3, None, false);
    run("stuck", OP_DISPLAY_FINISH, 14, 15, 3, None, true);
    run("still-busy", OP_DISPLAY_START, 15, 16, 3, None, true);
    run("released", OP_DISPLAY, 16, 17, 3, None, false);
}

fn uc8253() {
    // Null selects the built-in LUTs. No external configuration is retained.
    let mut panel = unsafe { Uc8253::new(792, 528, std::ptr::null()).unwrap() };
    x3("uc8253", |bus, rows, operation, mode, update| {
        let req = Request {
            operation,
            mode,
            flags: FLAG_RESIDENT_SOURCE,
            ..Request::default()
        };
        panel.execute_home_source(bus, req, Some(rows), Some(update))
    });

    let mut bus = Wire::default();
    let mut rows = Rows::new(99);
    for (name, operation, salt) in [
        ("base", OP_GRAY_BEGIN, 0),
        ("lsb", OP_GRAY_LSB, 0x33),
        ("msb", OP_GRAY_MSB, 0x55),
        ("gray", OP_GRAY_DISPLAY, 0),
        ("mono", OP_GRAY_CLEANUP, 0),
        ("after-gray", OP_DISPLAY, 0),
        ("window-again", OP_DISPLAY, 0),
    ] {
        bus.step("uc8253", name);
        rows.salt = salt;
        let req = Request {
            operation,
            mode: if operation == OP_GRAY_BEGIN { 0 } else { 2 },
            arg: 2,
            flags: FLAG_RESIDENT_SOURCE,
            ..Request::default()
        };
        let previous = if name == "window-again" { 18 } else { 17 };
        let home = HomeUpdate {
            previous,
            current: previous + 1,
            first: 5,
            end: 8,
        };
        panel
            .execute_home_source(&mut bus, req, Some(&mut rows), Some(home))
            .unwrap();
    }
    assert!(!bus.selected);
}
