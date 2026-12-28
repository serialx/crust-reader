#![forbid(unsafe_code)]
extern crate std;
use xp_ui::settings::view::{Content, Resources, Row};
use xp_ui::{
    list::{Rows, Style},
    scene::{Arena, Command, Error, Kind, Rect, Refresh},
};

struct Metrics {
    label_width: i16,
    label_height: i32,
    subtitle_height: i32,
}
impl Resources for Metrics {
    fn window(&mut self, _: u16, _: u16) -> Result<(), Error> {
        Ok(())
    }
    fn row(&mut self, _: u16) -> Result<Row, Error> {
        Ok(Row {
            label: 1,
            subtitle: 2,
            value: 3,
            enabled: 1,
            ..Row::default()
        })
    }
    fn width(&mut self, handle: u32, _: i32, _: u8) -> Result<i32, Error> {
        Ok(if handle == 1 {
            "A long network or plugin name".len() as i32 * 10
        } else {
            32
        })
    }
    fn height(&mut self, handle: u32, _: i32, _: u8, _: u8, width: i16) -> Result<i32, Error> {
        if handle == 1 {
            assert_eq!(width, self.label_width);
            Ok(self.label_height)
        } else {
            Ok(self.subtitle_height)
        }
    }
    fn line(&mut self, font: i32) -> Result<i32, Error> {
        Ok(if font == 0 { 18 } else { 24 })
    }
}

#[test]
fn wrapped_subtitles_match_sdk_row_measurements() {
    for width in [120, 240] {
        for padding in [-1, 0, 8] {
            for minimum in [36, 70] {
                for lines in [1, 2, 3, 16] {
                    for balance in [false, true] {
                        for text in 0..3 {
                            // SDK measurements at 10 px per character and 18 px per subtitle line.
                            let label = match (width, balance) {
                                (120, _) => 54,
                                (_, true) => 134,
                                _ => 174,
                            };
                            let subtitle = 18
                                * match (lines, text) {
                                    (1, _) | (_, 1) => 1,
                                    (_, 0) => 0,
                                    _ => lines.min(if width == 120 { 5 } else { 2 }),
                                };
                            let inset = match (padding, minimum) {
                                (-1, 70) => 28,
                                (8, _) => 16,
                                _ => 0,
                            };
                            let total = minimum.max(48 + subtitle + inset);
                            check(
                                width, padding, minimum, lines, balance, label, subtitle, total,
                            );
                        }
                    }
                }
            }
        }
    }
}
fn check(
    width: i32,
    padding: i32,
    minimum: i32,
    lines: i32,
    balance: bool,
    label: i32,
    subtitle_height: i32,
    total: i32,
) {
    let mut metrics = Metrics {
        label_width: label as i16,
        label_height: 48,
        subtitle_height: subtitle_height,
    };
    let mut rows = Content::new(&mut metrics, 1, 0, padding as i16, 2, 8);
    rows.subtitle_lines = lines as u8;
    rows.balance_value = balance;
    let style = Style {
        font: 1,
        padding: 8,
        row_height: minimum as i16,
        ..Style::default()
    };
    let height = rows.height(0, width as i16, style).unwrap();
    assert_eq!(
        i32::from(height),
        total,
        "width {width}, padding {padding}, lines {lines}"
    );
    let mut commands = [Command::default(); 3];
    let mut arena = Arena::new(&mut commands, &mut [], &mut []).unwrap();
    rows.paint(
        &mut arena,
        0,
        Rect {
            w: width as i16,
            h: height,
            ..Rect::default()
        },
        style,
        0,
        1,
    )
    .unwrap();
    let scene = arena.finish(Refresh::None, 1).unwrap();
    let subtitle = scene.commands.iter().find(|c| c.resource == 2).unwrap();
    assert_eq!(subtitle.kind, Kind::TextHandle as u8);
    assert_eq!(subtitle.max_lines, lines as u8);
    assert_eq!(i32::from(subtitle.rect.h), subtitle_height);
    assert_eq!(subtitle.rect.w, width as i16 - 16);
    assert_eq!(
        i32::from(subtitle.rect.y),
        ((total - 48 - subtitle_height) / 2).max(0) + 48
    );
}
