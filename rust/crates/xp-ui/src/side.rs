//! The keyboard arrows stay in screen coordinates, independent of front button order.
#![forbid(unsafe_code)]

use crate::{
    scene::{Command, Kind, Rect},
    theme::Theme,
};

/// Emit outlines and clockwise text in drawing order. A stacked Classic pair
/// shares the centre rule, so it records seven lines instead of two frames.
pub fn keyboard(
    theme: Theme,
    width: i16,
    edge: bool,
    mut shape: impl FnMut(Command),
    mut measure: impl FnMut(&[u8], bool) -> (i32, i32),
    mut rotated: impl FnMut(&[u8], i32, i32),
) {
    if width <= 0 {
        return;
    }
    let lyra = theme.is_lyra();
    let w = theme.side_button_hints_width();
    let h = if lyra { 78 } else { 80 };
    let margin = if lyra { 0 } else { 4 };
    let right = width - w - margin;
    let mut frame = |x, y, left| {
        shape(Command {
            kind: Kind::Stroke as u8,
            rect: Rect { x, y, w, h },
            width: 1,
            radius: if lyra { 6 } else { 0 },
            corners: if !lyra {
                15
            } else if left {
                10
            } else {
                5
            },
            ..Command::default()
        })
    };
    let mut label = |text: &[u8], x: i16, y: i16| {
        let (advance, ascender) = measure(text, !lyra);
        let offset = if lyra {
            0
        } else {
            (i32::from(w) - ascender) / 2
        };
        rotated(
            text,
            i32::from(x) + offset,
            i32::from(y) + (i32::from(h) + advance) / 2,
        );
    };
    if edge {
        frame(margin, 155, true);
        label(b">", margin, 155);
        frame(right, 155, false);
        label(b"<", right, 155);
        return;
    }
    let top = 345;
    if lyra {
        frame(right, top, false);
        frame(right, top + h + 5, false);
    } else {
        let mut line = |x, y, w, h| {
            shape(Command {
                kind: Kind::Line as u8,
                rect: Rect { x, y, w, h },
                width: 1,
                corners: 15,
                ..Command::default()
            })
        };
        for y in [top, top + h] {
            line(right, y, w - 1, 0);
            line(right, y, 0, h - 1);
            line(right + w - 1, y, 0, h - 1);
        }
        line(right, top + 2 * h - 1, w - 1, 0);
    }
    // On Lyra the first arrow is inset by the same gap as the second.
    let first = top + if lyra { 5 } else { 0 };
    label(b">", right, first);
    label(b"<", right, first + h);
}
