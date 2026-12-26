//! Share the ordered label sequence with native chrome. Preparation packs resolved
//! positions and terminated lines in the owner's single allocation. Replay only reads.
use super::cursor::{Cursor, Phase, Row};
use super::*;
use crate::app::text_fit::Wrap;
use core::{
    ffi::CStr,
    ptr::{self, NonNull},
};

extern "C" {
    fn xp_native_prepared_current(renderer: *mut c_void) -> Option<NonNull<Cursor>>;
    fn xp_native_prepared_lines(cursor: &mut Cursor, index: usize, lines: &mut Lines) -> bool;
    fn xp_native_prepared_reserve(lines: &mut Lines, capacity: usize, count: usize) -> bool;
}

pub(super) unsafe fn active(renderer: *mut c_void) -> bool {
    xp_native_prepared_current(renderer).is_some()
}

#[repr(C)]
struct Lines {
    slot: *mut c_void,
    positions: *mut Position,
    bytes: *mut u8,
    count: *mut usize,
    font: i32,
    style: u8,
    black: bool,
}

#[repr(C)]
struct Position {
    x: i32,
    y: i32,
    font: i32,
    ink_width: i16,
}
const _: () = assert!(size_of::<Position>() == 16);

#[inline(never)]
pub(in crate::app) unsafe fn paint(c: &Command, bytes: &[u8], target: &Target, cache: bool) {
    let Some(mut cursor) = xp_native_prepared_current(target.native) else {
        return;
    };
    let replay = cursor.as_ref().phase == Phase::Replaying;
    let run = Run::new(target, cache);
    let plain = c.max_lines == 0;
    let mut lines = Lines {
        slot: ptr::null_mut(),
        positions: ptr::null_mut(),
        bytes: ptr::null_mut(),
        count: ptr::null_mut(),
        font: c.font,
        style: if plain { c.style } else { c.style & 1 },
        black: c.paint != 1,
    };
    let r = c.rect;
    let empty = bytes.is_empty() || (!plain && (r.w <= 0 || r.h <= 0));
    // Even an empty label advances the cursor, so later native and Rust runs stay aligned.
    let Some(index) = cursor.as_mut().take(Row::Label) else {
        return;
    };
    if !xp_native_prepared_lines(cursor.as_mut(), index, &mut lines) {
        cursor.as_mut().phase = Phase::Failed;
        return;
    }
    if replay {
        let mut start = lines.bytes;
        for i in 0..*lines.count {
            let p = &*lines.positions.add(i);
            let line = CStr::from_ptr(start.cast()).to_bytes();
            run.replay(lines.font, p.font, p.x, p.y, line, lines.style, lines.black);
            start = start.add(line.len() + 1);
        }
        return;
    }
    if empty {
        return;
    }
    if xp_core::textm::native::needs_bidi_workspace(bytes, -1) {
        if crate::font_registry::acquire_bidi().is_null() {
            cursor.as_mut().phase = Phase::Failed;
            return;
        }
        crate::font_registry::xp_native_bidi_release();
    }
    let (width, height) = if plain { (0, 0) } else { metrics(&run, c) };
    if !plain && width <= 0 {
        return;
    }
    let limit = usize::from(c.max_lines);
    let single = plain || run.width_styled(c.font, bytes, lines.style) <= width;
    let (capacity, slots) = if single {
        (bytes.len() + 1, 1)
    } else {
        let slots = bytes.len().min(limit);
        (bytes.len() + slots + 4, slots)
    };
    if !xp_native_prepared_reserve(&mut lines, capacity, slots) {
        cursor.as_mut().phase = Phase::Failed;
        return;
    }
    let count = if single {
        ptr::copy_nonoverlapping(bytes.as_ptr(), lines.bytes, bytes.len());
        *lines.bytes.add(bytes.len()) = 0;
        1
    } else {
        let fit = Fit {
            services: Measure::Run(&run),
            font: c.font,
            bold: lines.style != 0,
            width,
        };
        pack(
            &fit,
            bytes,
            core::slice::from_raw_parts_mut(lines.bytes, capacity),
            limit,
        )
    };
    let mut y = if plain {
        r.y.into()
    } else {
        first_top(c, count, height)
    };
    let mut start = lines.bytes;
    for i in 0..count {
        let line = CStr::from_ptr(start.cast()).to_bytes();
        let (x, top) = if plain {
            (r.x.into(), y)
        } else {
            align(&run, c, line, y)
        };
        let (font, baseline) = run.place(c.font, line, lines.style);
        lines.positions.add(i).write(Position {
            x,
            y: top + baseline,
            font,
            ink_width: -1,
        });
        start = start.add(line.len() + 1);
        y += height;
    }
    *lines.count = count;
}

fn pack(fit: &Fit<'_>, mut rest: &[u8], mut out: &mut [u8], limit: usize) -> usize {
    let mut count = 0;
    while !rest.is_empty() && count < limit {
        if count + 1 == limit {
            // The final width probe uses the same strict ellipsis fit as the SDK.
            out[..rest.len()].copy_from_slice(rest);
            let mut n = rest.len();
            if fit.measure(rest) > fit.width {
                let mut low = 0;
                let mut high = rest.iter().filter(|&&b| b & 0xc0 != 0x80).count();
                let candidate = |out: &mut [u8], chars| {
                    let end = rest
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| **b & 0xc0 != 0x80)
                        .nth(chars)
                        .map_or(rest.len(), |(i, _)| i);
                    out[..end].copy_from_slice(&rest[..end]);
                    out[end..end + 3].copy_from_slice("…".as_bytes());
                    end + 3
                };
                while low < high {
                    let mid = low + (high - low).div_ceil(2);
                    let len = candidate(out, mid);
                    if fit.measure(&out[..len]) < fit.width {
                        low = mid;
                    } else {
                        high = mid - 1;
                    }
                }
                n = candidate(out, low);
            }
            out[n] = 0;
            return count + 1;
        }
        let (line, next) = fit.next_line(rest, Wrap::Title);
        if !line.is_empty() {
            out[..line.len()].copy_from_slice(line);
            out[line.len()] = 0;
            out = &mut out[line.len() + 1..];
            count += 1;
        }
        rest = next;
    }
    count
}
