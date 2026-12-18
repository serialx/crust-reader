//! Host preparation for theme reload. The stored choice and the installed
//! chrome can disagree after a rejected allocation or a Cover Grid fallback.
use std::io::{self, BufRead};

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Theme {
    Classic,
    Lyra,
    ThreeCovers,
    RoundedRaff,
}

struct Style {
    theme: Theme,
    file_icons: bool,
    battery_bars: bool,
    tile_height: u16,
    row_height: u8,
    centered_title: bool,
    centered_clock: bool,
    tab_height: u8,
    hint_height: u8,
    popup_radius: u8,
    progress_outline: bool,
    field_thickness: u8,
}

const CLASSIC: Style = Style {
    theme: Theme::Classic,
    file_icons: false,
    battery_bars: false,
    tile_height: 400,
    row_height: 30,
    centered_title: true,
    centered_clock: false,
    tab_height: 50,
    hint_height: 40,
    popup_radius: 0,
    progress_outline: false,
    field_thickness: 1,
};
const LYRA: Style = Style {
    theme: Theme::Lyra,
    file_icons: true,
    battery_bars: true,
    tile_height: 242,
    row_height: 40,
    centered_title: false,
    tab_height: 48,
    popup_radius: 6,
    ..CLASSIC
};
const THREE: Style = Style {
    theme: Theme::ThreeCovers,
    tile_height: 300,
    ..LYRA
};
const ROUNDED: Style = Style {
    theme: Theme::RoundedRaff,
    tile_height: 325,
    row_height: 42,
    centered_title: false,
    centered_clock: true,
    popup_radius: 18,
    progress_outline: true,
    field_thickness: 2,
    ..CLASSIC
};

fn style(stored: u8) -> Option<&'static Style> {
    match stored {
        0 => Some(&CLASSIC),
        1 | 4 => Some(&LYRA),
        2 => Some(&THREE),
        3 => Some(&ROUNDED),
        _ => None,
    }
}

enum Reload {
    Install(&'static Style),
    Invalidate,
    Keep,
    Fatal,
}

fn reload(stored: u8, allocated: bool) -> Reload {
    match style(stored) {
        None => Reload::Invalidate,
        Some(next) if allocated => Reload::Install(next),
        Some(next) if next.theme == Theme::Lyra => Reload::Keep,
        Some(_) => Reload::Fatal,
    }
}

fn main() {
    let mut count = 0;
    for line in io::stdin().lock().lines() {
        let row = line.unwrap();
        let values: Vec<u16> = row.split_whitespace().map(|v| v.parse().unwrap()).collect();
        let [before, requested, _hot, deny, psram, observed @ ..] = values.as_slice() else {
            panic!("short theme record: {row}");
        };
        let stored = u8::try_from(*requested).unwrap();
        let previous = style(u8::try_from(*before).unwrap()).unwrap();
        let (s, threw, logged, cache_valid) = match reload(stored, *deny == 0) {
            Reload::Install(next) => (next, 0, 0, 0),
            Reload::Invalidate => (previous, 0, 0, 0),
            Reload::Keep => (previous, 0, 1, 1),
            Reload::Fatal => (previous, 1, 0, 1),
        };
        let expected = [
            style(stored).is_some() as u16,
            threw,
            logged,
            cache_valid,
            (stored == 4 && *psram != 0) as u16,
            s.theme as u16,
            s.file_icons as u16,
            s.battery_bars as u16,
            s.tile_height,
            s.row_height.into(),
            s.centered_title as u16,
            s.centered_clock as u16,
            s.tab_height.into(),
            s.hint_height.into(),
            s.popup_radius.into(),
            s.progress_outline as u16,
            s.field_thickness.into(),
        ];
        assert_eq!(observed, expected, "native trace {row}");
        count += 1;
    }
    assert_eq!(count, 240);
}
