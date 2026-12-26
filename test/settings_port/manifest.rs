#![forbid(unsafe_code)]
#[path = "../../rust/crates/xp-ffi/src/json/window.rs"]
mod window;
use std::io::{self, Read, Write};
use window::Window;

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let mut values = input.split_whitespace();
    let size: usize = values.next().unwrap().parse().unwrap();
    let bytes: Vec<u8> = values
        .by_ref()
        .take(size)
        .map(|v| v.parse().unwrap())
        .collect();
    let mut window = Window::default();
    let mut pos = 0;
    let mut out = io::BufWriter::new(io::stdout());
    while let Some(offset) = values.next() {
        let offset = offset.parse().unwrap();
        let len: usize = values.next().unwrap().parse().unwrap();
        let fault: i32 = values.next().unwrap().parse().unwrap();
        if fault < 0 {
            window = if fault == -2 {
                Window::default()
            } else {
                Window::new()
            };
            continue;
        }
        let mut buf = [0; 600];
        let ok = window.read(size, offset, &mut buf[..len], |start, dest| {
            if start != pos {
                write!(out, "S{start} ").unwrap();
                if fault == 1 {
                    return false;
                }
                pos = start;
            }
            write!(out, "R{} ", dest.len()).unwrap();
            let n = dest.len().saturating_sub(usize::from(fault == 2));
            dest[..n].copy_from_slice(&bytes[pos..pos + n]);
            pos += n;
            n == dest.len()
        });
        if ok {
            out.write_all(b"Y")?;
            out.write_all(&buf[..len])?;
        } else {
            out.write_all(b"N")?;
        }
        out.write_all(b"\n")?;
    }
    let mut out = [0; 2];
    assert!(!window.read(usize::MAX, usize::MAX - 1, &mut out, |_, _| panic!()));
    Ok(())
}
