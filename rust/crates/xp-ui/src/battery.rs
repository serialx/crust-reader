//! Status battery ink shared by the buffered reader and recorded status layers.
//! Header batteries use the SDK indicator, which has a different outline.
#![forbid(unsafe_code)]

use crate::reader::status::Facts;

/// Reserve the hint strip before placing the X3 preview. The reader's status
/// height includes the progress bar on this panel.
pub fn preview(f: &mut Facts, hints: i32, caption_width: i32) -> (i16, i16) {
    f.screen_height -= hints;
    (
        ((f.screen_width - caption_width) / 2) as i16,
        (f.screen_height - f.status_height - 40) as i16,
    )
}

/// Emit at most eighteen pieces, in recording order. No sensor access on replay.
pub fn spans<T>(
    target: &mut T,
    f: &Facts,
    x: i32,
    y: i32,
    fill: impl Fn(&mut T, i32, i32, i32, i32, bool),
    pixel: impl Fn(&mut T, i32, i32),
) {
    let (w, h) = (f.battery_width, f.battery_height);
    for (dx, dy, width, height) in [
        (1, 0, w - 3, 1),
        (1, h - 1, w - 3, 1),
        (0, 1, 1, h - 2),
        (w - 2, 1, 1, h - 2),
        (w, 4, 1, h - 8),
    ] {
        fill(target, x + dx, y + dy, width, height, true);
    }
    pixel(target, x + w - 1, y + 3);
    pixel(target, x + w - 1, y + h - 4);
    if f.battery_style != 0 {
        if f.charging != 0 {
            fill(target, x + 2, y + 2, w - 5, h - 4, true);
        } else {
            for (threshold, dx) in [(10, 2), (40, 6), (70, 10)] {
                if f.battery_percent > threshold {
                    fill(target, x + dx, y + 2, 3, h - 4, true);
                }
            }
        }
    } else {
        if w <= 5 || h <= 4 {
            return;
        }
        let mut width = (i32::from(f.battery_percent) * (w - 5) / 100 + 1).min(w - 5);
        if f.charging != 0 {
            width = width.max(8.min(w - 5));
        }
        fill(target, x + 2, y + 2, width, h - 4, true);
    }
    if f.charging != 0 {
        for (dy, (dx, width)) in [
            (4, 2),
            (3, 2),
            (2, 4),
            (3, 2),
            (2, 2),
            (1, 4),
            (2, 2),
            (1, 2),
        ]
        .into_iter()
        .enumerate()
        {
            fill(target, x + 4 + dx, y + 2 + dy as i32, width, 1, false);
        }
    }
}
