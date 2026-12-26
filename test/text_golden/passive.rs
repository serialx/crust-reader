// SAFETY(unsafe_code): Standalone host build imports the production byte buffers and scene types.
//! Feed the production Rust layout the SDK metrics measured by ThemeTextPixels.
//! Replay its operations through the same renderer as the frozen C++.
// The imported scene and fallible buffer use their existing unsafe contracts.
#![allow(dead_code)]

#[path = "../../rust/crates/xp-ui/src/network/wifi_resources/mod.rs"]
pub mod wifi_resources;
mod wifi {
    pub fn signal_strength(_: i32) -> u8 {
        unreachable!("header used a scan row")
    }
}
mod network {
    pub use super::wifi_resources;
}
#[path = "../../rust/crates/xp-ui/src/header.rs"]
mod header;
#[path = "../../rust/crates/xp-ui/src/scene.rs"]
mod scene;
#[path = "../../rust/crates/xp-ui/src/theme.rs"]
mod theme;

use header::passive::{Content, Layout, Measured};
use scene::{Kind, Rect};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn rect(r: Rect) -> String {
    format!("{} {} {} {}", r.x, r.y, r.w, r.h)
}

fn check_cut() {
    use header::passive::home_title;
    use scene::Command;
    let mut cmd = Command {
        font: 17,
        style: 1,
        ..Default::default()
    };
    cmd.rect.w = 6;
    let mut cut = Command {
        generation: 42,
        ..Default::default()
    };
    let mut line = wifi_resources::SmallZ::new();
    let title = "aébbbbbb".as_bytes();
    let width = |bytes: &[u8]| bytes.len() as i32;
    let short = b"short";
    let fit = home_title(&mut line, None, &cmd, 42, short, width).unwrap();
    assert_eq!(fit.as_ptr(), short.as_ptr());
    let fit = home_title(&mut line, None, &cmd, 42, title, width).unwrap();
    assert_eq!(fit, "a…".as_bytes());
    let fit = home_title(&mut line, Some(&mut cut), &cmd, 42, title, width).unwrap();
    // Native truncatedText uses strict < for an ellipsized candidate.
    assert_eq!(fit, "a…".as_bytes());
    cmd.rect.w = 7;
    let fit = home_title(&mut line, Some(&mut cut), &cmd, 42, title, width).unwrap();
    assert_eq!(fit, "aé…".as_bytes());
    assert_eq!(cut.text_len, 3);
    assert_eq!(
        home_title(&mut line, Some(&mut cut), &cmd, 42, title, |_| panic!(
            "cached cut measured again"
        ))
        .unwrap(),
        "aé…".as_bytes()
    );
    let mut measures = 0;
    home_title(&mut line, Some(&mut cut), &cmd, 43, title, |z| {
        measures += 1;
        width(z)
    })
    .unwrap();
    assert!(measures > 0);
    cmd.rect.w = title.len() as i16;
    assert_eq!(
        home_title(&mut line, Some(&mut cut), &cmd, 42, title, width).unwrap(),
        title
    );
    assert_eq!(cut.text_len, 0);
}

fn main() {
    check_cut();
    compare(&["passive"], 960);
    compare(&["rust-family", "792"], 512);
    compare(&["rust-family", "800"], 512);
}

fn compare(args: &[&str], expected: usize) {
    let mut child = Command::new(std::env::args_os().nth(1).unwrap())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut out = child.stdin.take().unwrap();
    let mut count = 0;
    let mut detached = None;
    let mut titles = 0;
    let mut samples = 0;
    let mut counter = [0; 16];
    for (index, total, expected) in [
        (0, 1, ""),
        (17, 18, "18/18"),
        (7, 123, "8/123"),
        (i32::MAX - 1, i32::MAX, "2147483647/2147"),
    ] {
        assert_eq!(
            header::passive::page_counter(&mut counter, index, total),
            expected.as_bytes()
        );
        assert_eq!(counter[expected.len()], 0);
    }
    while let Some(line) = lines.next() {
        let line = line.unwrap();
        if let Some(values) = line.strip_prefix("sample ") {
            let (level, charging) = values.split_once(' ').unwrap();
            let (x, y) = detached.unwrap();
            header::passive::battery_ink(
                x,
                y,
                level.parse().unwrap(),
                charging == "1",
                |x, y, w, h, ink| {
                    if w > 0 {
                        writeln!(out, "{} {x} {y} {w} {h}", if ink { 1 } else { 2 }).unwrap();
                    }
                },
            );
            writeln!(out, "0").unwrap();
            out.flush().unwrap();
            samples += 1;
            continue;
        }
        let Some(values) = line.strip_prefix("passive ") else {
            continue;
        };
        let v: Vec<i16> = values
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let bounds = |y, w, h| Rect { x: 0, y, w, h };
        let physical: Vec<i16> = lines
            .next()
            .unwrap()
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let mask = physical[1];
        let publish = physical[2] != 0;
        let m = Measured {
            rect: bounds(v[7], v[8], v[9]),
            left: v[10],
            right: v[11],
            corner: v[12],
            offset: v[13],
            drop: v[14],
            line: v[15],
            title_ink: bounds(v[16], 0, v[17]),
            clock_ink: bounds(v[18], v[19], v[20]),
            percent_ink: bounds(v[21], v[22], v[23]),
            trailing_width: v[24],
            label_line: v[25],
            show_percent: v[26] != 0,
            touch: physical[0] != 0,
            screen: bounds(0, physical[3], physical[4]),
            min_touch: physical[5],
            ..Default::default()
        };
        let c = Content {
            theme: theme::Theme::installed(v[0] as u8),
            title: v[1] != 0,
            trailing: v[2] != 0 && mask != -3,
            search: v[3] != 0,
            back: mask & 1 != 0,
            library: mask >= 0,
            refresh: mask >= 0 && mask & 4 != 0,
            clock: v[6] != 0,
        };
        let mut plan = Layout::default();
        m.prepare(&c, &mut plan);
        if mask == -3 && v[2] != 0 {
            plan.page_label(&m, m.trailing_width);
            assert_eq!(plan.trailing.max_lines, 0);
            let first = (plan.title, plan.trailing);
            plan.page_label(&m, m.trailing_width);
            assert_eq!((plan.title, plan.trailing), first);
        }
        let shape = |out: &mut std::process::ChildStdin, c: scene::Command| {
            if c.rect.w > 0 {
                writeln!(
                    out,
                    "{} {}",
                    if c.kind == Kind::Stroke as u8 {
                        3
                    } else {
                        1 + c.paint
                    },
                    rect(c.rect)
                )
                .unwrap()
            }
        };
        let label = |out: &mut std::process::ChildStdin, c: scene::Command, id: u8| {
            if c.max_lines > 0 || (id == 6 && c.rect.w > 0) {
                writeln!(out, "{} {} {}", id, rect(c.rect), c.align).unwrap()
            }
        };
        shape(&mut out, plan.panel);
        shape(&mut out, plan.rule);
        writeln!(
            out,
            "4 {} {} {}",
            rect(plan.back),
            rect(plan.search),
            rect(plan.refresh)
        )
        .unwrap();
        label(&mut out, plan.trailing, 6);
        label(&mut out, plan.title, 5);
        if mask == -3 {
            let (r, inset) = plan.detached(&m).unwrap();
            detached = Some((i32::from(r.x + r.w - inset - 18), i32::from(r.y + 4)));
            titles += 1;
            writeln!(out, "0").unwrap();
            out.flush().unwrap();
            continue;
        }
        if let Some(bolt) =
            plan.battery(v[4] as u16, v[5] != 0, publish, |cmd| shape(&mut out, cmd))
        {
            for (row, bits) in header::BOLT.iter().enumerate() {
                for col in 0..5 {
                    if bits & (128 >> col) != 0 {
                        writeln!(out, "2 {} {} 1 1", bolt.x + col, bolt.y + row as i16).unwrap()
                    }
                }
            }
        }
        if publish {
            plan.hits(&m, |id, r| writeln!(out, "9 {} {}", rect(r), id).unwrap());
        }
        label(&mut out, plan.level, 7);
        label(&mut out, plan.clock, 8);
        writeln!(out, "0").unwrap();
        out.flush().unwrap();
        count += 1;
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(count, expected);
    if args[0] == "rust-family" {
        assert_eq!((titles, samples), (64, 2304));
    }
    println!("{count} header pictures and controls matched");
}
