//! Asset byte layouts and streaming JPEG post-processing. Platform codecs and I/O are borrowed.
pub mod jpeg;

use xp_gif::bmp::bmp_header;

/// The source is the panel-native 1bpp plane; rows are emitted in BMP bottom-up order.
pub fn screenshot(
    frame: &[u8],
    width: usize,
    height: usize,
    orientation: u8,
    write: &mut dyn FnMut(&[u8]) -> bool,
) -> u32 {
    if width == 0
        || height == 0
        || !width.is_multiple_of(8)
        || width > i32::MAX as usize
        || height > i32::MAX as usize
    {
        return 1;
    }
    let Some(bytes) = (width / 8).checked_mul(height) else {
        return 1;
    };
    if frame.len() < bytes {
        return 1;
    }
    let (w, h) = match orientation {
        0 | 2 => (height, width),
        1 | 3 => (width, height),
        _ => return 1,
    };
    let row_size = w.div_ceil(32) * 4;
    if row_size
        .checked_mul(h)
        .is_none_or(|size| size > u32::MAX as usize - 62)
    {
        return 1;
    }
    let mut header = [0; 70];
    let len = bmp_header(w as u32, h as i32, 1, &mut header);
    if !write(&header[..len]) {
        return 1;
    }
    // Stream wide rows in chunks, including the final four-byte alignment padding.
    let mut row = [0; 128];
    for y in (0..h).rev() {
        for start in (0..row_size).step_by(row.len()) {
            let count = row.len().min(row_size - start);
            row[..count].fill(0);
            for x in start * 8..w.min((start + count) * 8) {
                let (sx, sy) = match orientation {
                    0 => (y, height - 1 - x),
                    1 => (width - 1 - x, height - 1 - y),
                    2 => (width - 1 - y, x),
                    _ => (x, y),
                };
                let bit = (frame[sy * (width / 8) + sx / 8] >> (7 - sx % 8)) & 1;
                row[x / 8 - start] |= bit << (7 - x % 8);
            }
            if !write(&row[..count]) {
                return 1;
            }
        }
    }
    0
}

pub fn qr_plan(text: &[u8]) -> (usize, u8, usize) {
    let length = if text.len() > 2953 {
        crate::utf8::safe_truncate(&text[..2953])
    } else {
        text.len()
    };
    let version = match length {
        0..=114 => 4,
        115..=395 => 10,
        396..=1066 => 20,
        1067..=2110 => 30,
        _ => 40,
    };
    let size = version as usize * 4 + 17;
    (length, version, (size * size).div_ceil(8))
}

/// Select the version before applying the original encoder's strlen semantics.
pub fn qr_bitmap_plan(text: &[u8]) -> (&[u8], u8, usize) {
    let (length, version, bytes) = qr_plan(text);
    let length = text[..length]
        .iter()
        .position(|b| *b == 0)
        .unwrap_or(length);
    (&text[..length], version, bytes)
}

pub fn paint_qr(
    surface: &mut crate::glyph::Surface<'_>,
    modules: &[u8],
    size: u8,
    bounds: [i32; 4],
) {
    qr_rectangles(modules, i32::from(size), bounds, &mut |left, top, side| {
        surface.fill(left, top, side, side, true)
    });
}

pub fn qr_rectangles(
    modules: &[u8],
    size: i32,
    bounds: [i32; 4],
    draw: &mut dyn FnMut(i32, i32, i32),
) {
    if !(1..=177).contains(&size) || modules.len() < ((size * size) as usize).div_ceil(8) {
        return;
    }
    let [x, y, width, height] = bounds;
    let px = (width.min(height) / size).max(1);
    let Some(display) = size.checked_mul(px) else {
        return;
    };
    let Some(ox) = width
        .checked_sub(display)
        .and_then(|v| x.checked_add(v / 2))
    else {
        return;
    };
    let Some(oy) = height
        .checked_sub(display)
        .and_then(|v| y.checked_add(v / 2))
    else {
        return;
    };
    if ox.checked_add(display).is_none() || oy.checked_add(display).is_none() {
        return;
    }
    for cy in 0..size {
        for cx in 0..size {
            let bit = (cy * size + cx) as usize;
            if modules[bit / 8] & (1 << (7 - bit % 8)) != 0 {
                draw(ox + px * cx, oy + px * cy, px);
            }
        }
    }
}
pub mod image;

#[cfg(not(target_arch = "riscv32"))]
mod memory;
