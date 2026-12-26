// SAFETY(unsafe_code): The viewer lends a pair of native scratch bands and a page owned by the current renderer.
//! The renderer draws the theme over one strip at a time. Keep only the
//! trailing bytes of each row and refuse any paint outside that area.
use super::{GlyphTarget, Page, EDGE};
use core::slice;

const ROWS: usize = 16;

fn save(before: &[u8], painted: &[u8], edge: &mut [u8], stride: usize) -> bool {
    let split = stride - EDGE;
    for ((old, new), dst) in before
        .chunks_exact(stride)
        .zip(painted.chunks_exact(stride))
        .zip(edge.chunks_exact_mut(EDGE))
    {
        let (body, end) = new.split_at(split);
        if body != &old[..split] {
            return false;
        }
        dst.copy_from_slice(end);
    }
    true
}

/// # Safety
/// The viewer holds the render lock, lending a unique page and two adjacent
/// scratch bands. Only the first band is painted between calls.
pub(in crate::app) unsafe fn next(page: &mut Page, band: &mut GlyphTarget, pass: u8) -> bool {
    if band.height != i32::from(page.panel_rows)
        || band.stride < EDGE as i32
        || band.stride > i32::MAX / (2 * ROWS as i32)
        || band.buffer.is_null()
        || !(0..=ROWS as i32).contains(&band.rows)
        || band.origin_y < 0
        || band.origin_y > band.height - band.rows
    {
        return false;
    }
    let stride = band.stride as usize;
    let capacity = ROWS * stride;
    if band.rows == 0 {
        if page.edge(pass).is_none() {
            return false;
        }
    } else {
        let Some(Some(edge)) = page.edges.get(usize::from(pass)) else {
            return false;
        };
        let len = band.rows as usize * stride;
        // SAFETY: the two disjoint initialized prefixes are from the previous
        // call. The saved edge has EDGE bytes for each of panel_rows rows.
        let (before, painted, destination) = unsafe {
            (
                slice::from_raw_parts(band.buffer.add(capacity), len),
                slice::from_raw_parts(band.buffer, len),
                slice::from_raw_parts_mut(edge.as_ptr(), page.edge_bytes()),
            )
        };
        if !save(
            before,
            painted,
            &mut destination[band.origin_y as usize * EDGE..],
            stride,
        ) {
            return false;
        }
    }
    band.origin_y += band.rows;
    band.rows = (band.height - band.origin_y).min(ROWS as i32);
    let len = band.rows as usize * stride;
    band.buffer_len = len as u32;
    if len > 0 {
        // SAFETY: image initializes the first len bytes. Each band has
        // capacity bytes and neither is borrowed across the native paint.
        unsafe {
            page.image(band, pass);
            band.buffer
                .copy_to_nonoverlapping(band.buffer.add(capacity), len);
        }
    }
    true
}
