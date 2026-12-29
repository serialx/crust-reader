#![deny(unsafe_code)]
//! Asset byte layouts and streaming JPEG post-processing. Platform codecs and I/O are borrowed.
pub mod jpeg;
pub mod qr;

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

fn qr_text(text: &[u8]) -> &[u8] {
    if text.len() > 2953 {
        &text[..crate::utf8::safe_truncate(&text[..2953])]
    } else {
        text
    }
}

pub fn qr_plan(text: &[u8]) -> (usize, u8, usize) {
    let (_, version, bytes) = qr_bitmap_plan(text);
    (qr_text(text).len(), version, bytes)
}

pub fn qr_bitmap_plan(text: &[u8]) -> (&[u8], u8, usize) {
    let text = qr_text(text);
    // Keep the legacy version for every valid matrix, including inputs with
    // an embedded NUL. Only byte mode can overflow these length bands.
    let (version, capacity, next) = match text.len() {
        0..=114 => (4, 78, 10),
        115..=395 => (10, 271, 20),
        396..=1066 => (20, 858, 30),
        1067..=2110 => (30, 1732, 40),
        _ => (40, 2953, 40),
    };
    let payload = text.split(|&b| b == 0).next().unwrap_or_default();
    let version = if payload.len() > capacity && qr::byte_mode(payload) {
        next
    } else {
        version
    };
    let size = version as usize * 4 + 17;
    (payload, version, (size * size).div_ceil(8))
}

// Preserve the owned-qr-encoder-INHERITED-EXCEPTION frame (test/stack_routes/report.py:73-80).
#[inline(never)]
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

/// The left and top edge of the centred code, and the whole pixels per module.
pub fn qr_origin(size: i32, bounds: [i32; 4]) -> Option<(i32, i32, i32)> {
    let [x, y, width, height] = bounds;
    let px = (width.min(height) / size).max(1);
    let display = size.checked_mul(px)?;
    let ox = x.checked_add(width.checked_sub(display)? / 2)?;
    let oy = y.checked_add(height.checked_sub(display)? / 2)?;
    ox.checked_add(display)?;
    oy.checked_add(display)?;
    Some((ox, oy, px))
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
    let Some((ox, oy, px)) = qr_origin(size, bounds) else {
        return;
    };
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

#[cfg(test)]
mod qr_tests {
    use super::{qr_origin, qr_rectangles};

    /// A recorded bitmap covers the same square as the painted modules.
    #[test]
    fn origin_matches_the_painted_modules() {
        for size in [33, 57, 97, 137, 177] {
            let bits = [0xff; (177usize * 177).div_ceil(8)];
            for bounds in [
                [0, 0, 480, 800],
                [20, 61, 440, 677],
                [13, 7, 501, 333],
                [5, 9, 100, 90],
                [0, 0, 0, 0],
            ] {
                let (x, y, px) = qr_origin(size, bounds).unwrap();
                let mut edges = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
                qr_rectangles(&bits, size, bounds, &mut |left, top, side| {
                    assert_eq!(side, px);
                    edges = [
                        edges[0].min(left),
                        edges[1].min(top),
                        edges[2].max(left + side),
                        edges[3].max(top + side),
                    ];
                });
                assert_eq!(edges, [x, y, x + px * size, y + px * size]);
            }
        }
        // The native recorder centred an oversized code with the same rounding.
        assert_eq!(qr_origin(177, [5, 9, 100, 90]), Some((-33, -34, 1)));
    }

    #[test]
    fn origin_refuses_an_overflow() {
        assert_eq!(qr_origin(33, [i32::MAX, 0, 480, 800]), None);
        assert_eq!(qr_origin(33, [0, i32::MAX, 480, 800]), None);
    }
}
