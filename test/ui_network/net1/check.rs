// SAFETY(unsafe_code): The clock oracle lends its private byte array to the real settings record.
use std::io::{self, BufRead};
use xp_ui::{
    catalog::view::{self, Layout},
    network::wifi_view,
    scene::Rect,
};
include!("candidate.rs");

fn style(row: xp_ui::list::Style) -> [i16; 9] {
    [
        row.row_height,
        row.row_gap,
        row.inset,
        row.padding,
        row.scroll_width,
        row.radius.into(),
        row.selection.into(),
        row.scroll_left.into(),
        row.bold.into(),
    ]
}

fn check(row: &str) -> usize {
    let (family, fields) = row.split_once(' ').unwrap();
    let v: Vec<i16> = fields
        .split_whitespace()
        .map(|x| x.parse().unwrap())
        .collect();
    let [kind, w, h, input] = <[i16; 4]>::try_from(&v[..4]).unwrap();
    let kind = kind as u8;
    let screen = Rect { x: 0, y: 0, w, h };
    match family {
        "wifi" => {
            let mut wifi = wifi_view::Layout {
                theme: kind,
                ..Default::default()
            };
            wifi.base.list.screen = screen;
            wifi.base.touch = input as u8;
            apply_theme(&mut wifi);
            let b = wifi.base;
            assert_eq!(style(b.list), v[4..13]);
            assert_eq!(
                [
                    b.top_padding,
                    b.header_height,
                    b.tab_height,
                    b.spacing,
                    b.side_padding,
                    wifi.popup_border.into(),
                    wifi.popup_radius.into()
                ],
                v[13..]
            );
            0
        }
        "catalog" => {
            let mut l = Layout {
                touch: input as u8,
                hints_height: v[25],
                ..Default::default()
            };
            l.list.screen = screen;
            let area = content(&mut l, kind, v[4] as u8);
            assert_eq!(style(l.list), v[5..14]);
            assert_eq!(
                [
                    l.top_padding,
                    l.header_height,
                    l.tab_height,
                    l.spacing,
                    l.side_padding,
                    l.popup_border.into(),
                    l.popup_radius.into(),
                    l.popup_padding,
                    l.popup_gap,
                    l.popup_side_margin,
                    l.selection_padding
                ],
                v[14..25]
            );
            let top = v[14] + v[15] + v[17];
            assert_eq!(
                [area.x, area.y, area.w, area.h],
                [0, top, w, h - top - v[25]]
            );
            1
        }
        "hit" => {
            let mut layout = Layout::default();
            layout.list.screen = screen;
            let inset = input;
            layout.list.area = Rect {
                x: 2 * inset,
                y: inset,
                w: w - 3 * inset,
                h: h - 3 * inset,
            };
            content(&mut layout, kind, xp_ui::catalog::state::BROWSER);
            let r = search_button(&layout, kind, v[6], v[5], v[4]);
            assert_eq!([r.x, r.y, r.w, r.h], v[7..11]);
            2
        }
        _ => panic!("unexpected record"),
    }
}

use crust_app::settings::{
    clock::{self, SyncResult},
    store::live::PREFIX,
    Settings,
};
use std::cell::Cell;
use std::sync::atomic::{AtomicU16, AtomicU8, Ordering::Relaxed};
use xp_ui::settings::table::record::Record;

static FIELDS: [AtomicU8; 704] = [const { AtomicU8::new(0) }; 704];
static LAYOUTS: AtomicU16 = AtomicU16::new(0);
static RESUME: AtomicU8 = AtomicU8::new(0);
fn live() -> Settings<'static> {
    Settings::new(FIELDS[..PREFIX].try_into().unwrap(), &LAYOUTS, &RESUME)
}

thread_local! {
    static TRACE: Cell<String> = Cell::default();
    static SUCCESS: Cell<bool> = Cell::new(false);
}
fn record() -> Record {
    // SAFETY: This single-threaded test uses the record only during the current clock case.
    unsafe { Record::new(FIELDS[0].as_ptr()) }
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
    let data: [u8; PREFIX] = std::array::from_fn(|i| FIELDS[i].load(Relaxed));
    assert!(data.iter().enumerate().all(|(i, &b)| i == 19 || b == 0));
    event(char::from(b'0' + data[19]));
}
fn save() {
    event('S');
    snapshot();
}
fn clocks(bits: u8, expected: &str) {
    FIELDS[19].store(bits & 1, Relaxed);
    SUCCESS.set(bits & 8 != 0);
    if bits & 2 != 0 {
        sync_clock(bits & 4 != 0);
    } else {
        automatic(bits & 4 != 0);
    }
    snapshot();
    assert_eq!(TRACE.take(), expected);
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
    let mut counts = [0; 3];
    for line in lines {
        counts[check(&line.unwrap())] += 1;
    }
    assert_eq!(counts, [64, 320, 1152]);
    let mut special = [0; 32];
    special[..2].copy_from_slice(&[0xfb, 0xff]);
    let keys = (0..=255u8).map(|seed| std::array::from_fn(|n| seed.wrapping_add(n as u8)));
    for key in keys.chain([[0; 32], [0xff; 32], special]) {
        let mut out = [0; 44];
        public_key_text(&key, &mut out);
        println!("{}", std::str::from_utf8(&out).unwrap());
    }
}
