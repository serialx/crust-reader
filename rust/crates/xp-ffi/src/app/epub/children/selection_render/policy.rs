#![forbid(unsafe_code)]

pub(super) fn low_memory(free: usize, largest: usize, count: usize) -> bool {
    const TEXT: usize = 4096 + 1;
    largest < TEXT || free < TEXT + count * 2 + 1024
}

// A tap consumes the press. A held drag must not inspect either edge.
pub(super) fn touch(
    ignore: bool,
    dragging: bool,
    held: impl FnOnce(&mut i32, &mut i32) -> bool,
    tapped: impl FnOnce(&mut i32, &mut i32) -> bool,
    pressed: impl FnOnce(&mut i32, &mut i32) -> bool,
) -> (i16, i16, bool, bool, bool) {
    let (mut x, mut y) = (0, 0);
    let holding = ignore || dragging;
    let down = holding && held(&mut x, &mut y);
    let tap = !holding && tapped(&mut x, &mut y);
    let press = !holding && !tap && pressed(&mut x, &mut y);
    (x as i16, y as i16, down, tap, press)
}
