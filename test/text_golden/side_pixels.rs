//! Feed the Rust recording to the same renderer as the frozen theme bodies.
#![forbid(unsafe_code)]
#![allow(dead_code)]
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[path = "../../rust/crates/xp-ui/src/scene.rs"]
mod scene;
#[path = "../../rust/crates/xp-ui/src/side.rs"]
mod side;
#[path = "../../rust/crates/xp-ui/src/theme.rs"]
mod theme;

fn main() {
    let mut renderer = Command::new(std::env::args_os().nth(1).unwrap())
        .arg("side-pixels")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut request = BufReader::new(renderer.stdout.take().unwrap());
    let mut reply = renderer.stdin.take().unwrap();
    let mut count = 0;
    let mut line = String::new();
    while request.read_line(&mut line).unwrap() != 0 {
        let [kind, width, edge, up, down, height]: [i32; 6] = line
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let mut ops = Vec::new();
        let mut labels = Vec::new();
        side::keyboard(
            theme::Theme::installed(kind as u8),
            width as i16,
            edge != 0,
            |c| ops.push(c),
            |s, center| {
                (
                    if s == b">" { up } else { down },
                    if center { height } else { 0 },
                )
            },
            |s, x, y| labels.push((s[0], x, y)),
        );
        writeln!(reply, "{} {}", ops.len(), labels.len()).unwrap();
        for c in ops {
            let scene::Rect { x, y, w, h } = c.rect;
            writeln!(
                reply,
                "{} {x} {y} {w} {h} {} {} {}",
                c.kind, c.width, c.radius, c.corners
            )
            .unwrap();
        }
        for (byte, x, y) in labels {
            writeln!(reply, "{byte} {x} {y}").unwrap();
        }
        reply.flush().unwrap();
        line.clear();
        count += 1;
    }
    assert!(renderer.wait().unwrap().success());
    assert_eq!(count, 2 * 4 * 4 * 2 * 2 * 2 * 2);
}
