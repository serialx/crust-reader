// SAFETY(unsafe_code): The clock oracle lends its private byte array to the real settings record.
use std::io::{self, BufRead};
use xp_ui::{
    catalog::view::{self, Layout},
    network::wifi_view,
    scene::Rect,
};
include!("candidate.rs");

fn check(row: &str) {
    let v: Vec<i16> = row.split_whitespace().map(|x| x.parse().unwrap()).collect();
    let [kind, w, h, inset, offset, minimum, drop] = <[i16; 7]>::try_from(&v[..7]).unwrap();
    let kind = kind as u8;
    let mut layout = Layout::default();
    layout.list.screen = Rect { x: 0, y: 0, w, h };
    layout.list.area = Rect {
        x: 2 * inset,
        y: inset,
        w: w - 3 * inset,
        h: h - 3 * inset,
    };
    content(&mut layout, kind, xp_ui::catalog::state::BROWSER);
    let r = search_button(&layout, kind, drop, minimum, offset);
    assert_eq!([r.x, r.y, r.w, r.h], v[7..11]);
    let mut wifi = wifi_view::Layout {
        theme: kind,
        ..Default::default()
    };
    apply_theme(&mut wifi);
    let b = wifi.base;
    let s = b.list;
    assert_eq!(
        [
            s.row_height,
            s.row_gap,
            s.inset,
            s.padding,
            s.scroll_width,
            s.radius.into(),
            s.selection.into(),
            s.scroll_left.into(),
            s.bold.into(),
            b.top_padding,
            b.header_height,
            b.tab_height,
            b.spacing,
            b.side_padding,
            wifi.popup_border.into(),
            wifi.popup_radius.into()
        ],
        v[11..]
    );
}

use std::cell::Cell;
use xp_ui::{
    model::Effect,
    settings::{actions, table::record::Record},
};

thread_local! {
    static SETTINGS: Cell<[u8; 4096]> = Cell::new([0; 4096]);
    static FAIL: Cell<usize> = Cell::new(0);
    static TRACE: Cell<String> = Cell::default();
    static SUCCESS: Cell<bool> = Cell::new(false);
}
fn record() -> Record {
    // SAFETY: This single-threaded test uses the record only during the current clock case.
    SETTINGS.with(|s| unsafe { Record::new(s.as_ptr().cast()) })
}
fn event(c: char) {
    let mut trace = TRACE.take();
    trace.push(c);
    TRACE.set(trace);
}
fn attempt() -> bool {
    event('A');
    SUCCESS.get()
}
fn snapshot() {
    let data = SETTINGS.get();
    assert!(data.iter().enumerate().all(|(i, &b)| i == 19 || b == 0));
    event(char::from(b'0' + data[19]));
}
fn save() {
    event('S');
    snapshot();
}
fn clocks(bits: u8, expected: &str) {
    let mut data = [0; 4096];
    data[19] = bits & 1;
    SETTINGS.set(data);
    SUCCESS.set(bits & 8 != 0);
    if bits & 2 != 0 {
        sync_clock(bits & 4 != 0);
    } else {
        automatic(bits & 4 != 0);
    }
    snapshot();
    assert_eq!(TRACE.take(), expected);
}

// Only intercept the two reservations made by the encoder. Keep all
// unrelated allocations (input parsing, the harness and output) untouched.
trait Request {
    fn reserve_under_test(&mut self, bytes: usize) -> Result<(), ()>;
}
impl Request for Vec<u8> {
    fn reserve_under_test(&mut self, bytes: usize) -> Result<(), ()> {
        if bytes == FAIL.get() {
            FAIL.set(0);
            Err(())
        } else {
            self.try_reserve_exact(bytes).map_err(|_| ())
        }
    }
}

fn main() {
    let input = io::stdin();
    let mut lines = input.lock().lines();
    for bits in 0..16 {
        clocks(
            bits,
            lines
                .next()
                .unwrap()
                .unwrap()
                .strip_prefix("clock ")
                .unwrap(),
        );
    }
    for (size, expected) in [(45, &b"-FAIL-"[..]), (48, b"")] {
        FAIL.set(size);
        assert_eq!(public_key_text(&[0; 32], &mut [0; 44]), expected);
        assert_eq!(FAIL.get(), 0);
    }
    let mut count = 0;
    for line in lines {
        check(&line.unwrap());
        count += 1;
    }
    assert_eq!(count, 1152);
    for seed in 0..=255u8 {
        let mut out = [0; 44];
        let key: [u8; 32] = std::array::from_fn(|n| seed.wrapping_add(n as u8));
        println!(
            "{}",
            std::str::from_utf8(public_key_text(&key, &mut out)).unwrap()
        );
    }
}
