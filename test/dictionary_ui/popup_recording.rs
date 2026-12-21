//! Compare ordered native renderer calls, including inactive and standalone progress.
use std::fmt::Write;
use std::io;
use xp_ui::{dictionary::popup::Layout, scene::Rect};

fn check(row: &str) {
    let (facts, actual) = row.split_once(" message").unwrap();
    let fields: Vec<i32> = facts
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let [w, h, width, line, ratio, mx, my, frame, radius, baseline, bold, inverted, bar_height, clamp, outline, outline_black, fill_black, percent] =
        <[i32; 18]>::try_from(fields).unwrap();
    let layout = Layout {
        screen: Rect {
            x: 0,
            y: 0,
            w: w as i16,
            h: h as i16,
        },
        top_ratio: f32::from_bits(ratio as u32),
        margin_x: mx as i16,
        margin_y: my as i16,
        frame: frame as i16,
        radius: radius as i16,
        text_y: baseline as i16,
        bold: bold as u8,
        inverted: inverted as u8,
        ..Layout::default()
    };
    let bounds = layout.bounds(width, line);
    let mut body = String::new();
    for layer in layout.body(bounds) {
        let c = layer.command();
        let Rect { x, y, w, h } = c.rect;
        write!(body, " F {x} {y} {w} {h} {} {}", c.radius, c.paint).unwrap();
    }
    let (x, y) = layout.text_origin(bounds);
    let mut expected = format!("{body} T {x} {y} loading {bold} {inverted}");
    if percent == i32::from(i16::MIN) {
        write!(
            expected,
            " ko hints{body} T {x} {y} failure {bold} {inverted}"
        )
        .unwrap();
    } else {
        let mut progress = String::new();
        if let Some((bar, fill)) =
            layout.progress(bounds.as_rect(), bar_height as i16, percent, clamp != 0)
        {
            if outline != 0 {
                write!(
                    progress,
                    " S {} {} {} {} 1 {}",
                    bar.x,
                    bar.y,
                    bar.w,
                    bar.h,
                    1 - outline_black
                )
                .unwrap();
            }
            if fill > 0 {
                write!(
                    progress,
                    " F {} {} {fill} {} 0 {}",
                    bar.x,
                    bar.y,
                    bar.h,
                    1 - fill_black
                )
                .unwrap();
            }
        }
        write!(expected, "{progress} progress{progress}").unwrap();
    }
    assert_eq!(actual, expected, "measurements and theme facts {facts}");
}

fn main() {
    let mut count = 0;
    for row in io::stdin().lines() {
        check(&row.unwrap());
        count += 1;
    }
    assert_eq!(count, 4 * 4 * 4 * 7);
    println!("{count} native popup recordings matched Rust geometry");
}
