//! The progress window of the X4 UC8279. A screen that changes only its progress
//! refreshes this window, if the panel shows the same picture around it.
use super::layers::{Frame, Panel, Ports, Receipt, ROWS, SEED};
use xp_core::glyph::GlyphTarget;
use xp_ui::scene::Rect;

fn mix(hash: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(hash, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

/// Panel columns and rows. The columns are a multiple of eight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Window {
    /// The panel bytes that hold a rectangle of the screen, as GfxRenderer::alignedWindow.
    pub(super) fn of(target: &GlyphTarget, r: Rect) -> Option<Self> {
        if r.w <= 0 || r.h <= 0 {
            return None;
        }
        let (width, height) = (target.width, target.height);
        let turn = |x: i32, y: i32| match target.orientation {
            0 => (y, height - 1 - x),
            1 => (width - 1 - x, height - 1 - y),
            2 => (width - 1 - y, x),
            _ => (x, y),
        };
        let (x, y) = (i32::from(r.x), i32::from(r.y));
        let (ax, ay) = turn(x, y);
        let (bx, by) = turn(x + i32::from(r.w) - 1, y + i32::from(r.h) - 1);
        let left = (ax.min(bx) & !7).max(0);
        let right = ((ax.max(bx) + 8) & !7).min(width);
        let top = ay.min(by).max(0);
        let bottom = (ay.max(by) + 1).min(height);
        (left < right && top < bottom).then_some(Self {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        })
    }

    /// The digest of all bytes outside the window. Zero means that it is not known.
    /// The strips end with the first one, which the installed source sends unpainted.
    fn outside(self, panel: Panel, mut paint: impl FnMut(usize) -> Option<*const u8>) -> u32 {
        if panel.height % ROWS != 0 {
            return 0;
        }
        let mut hash = SEED;
        for value in [self.x, self.y, self.w, self.h] {
            hash = (hash ^ value as u32).wrapping_mul(16_777_619);
        }
        let (left, right) = (self.x as usize / 8, (self.x + self.w) as usize / 8);
        let rows = self.y as usize..(self.y + self.h) as usize;
        for first in (0..panel.height).step_by(ROWS).rev() {
            let Some(strip) = paint(first) else { return 0 };
            // The strip holds ROWS complete rows until the next paint.
            let strip = unsafe { core::slice::from_raw_parts(strip, ROWS * panel.stride) };
            for (i, row) in strip.chunks_exact(panel.stride).enumerate() {
                if rows.contains(&(first + i)) {
                    hash = mix(hash, &row[..left]);
                    hash = mix(hash, &row[right..]);
                } else {
                    hash = mix(hash, row);
                }
            }
        }
        hash
    }
}

/// Describe an installed picture around `window` in its receipt. True means that
/// the panel shows the same surroundings, so a refresh of the window is enough.
/// `previous` is `Receipt::outside` of the shown picture.
#[inline(never)]
pub(super) unsafe fn unchanged<P: Ports>(
    frame: &Frame<P>,
    receipt: &mut Receipt,
    window: Option<Window>,
    previous: u32,
    abandon: impl FnOnce(),
) -> bool {
    let panel = frame.ports.panel();
    let strip = frame.ports.strip();
    let value = window.map_or(0, |window| {
        window.outside(panel, |first| {
            frame
                .paint(strip, first, ROWS)
                .then_some(strip.cast_const())
        })
    });
    receipt.set_outside(value);
    if value == 0 {
        // The panel reads the first strip without a new paint.
        let ready = panel
            .bands()
            .next()
            .is_some_and(|(y, n)| frame.paint(strip, y, n));
        if !ready {
            abandon();
        }
    }
    value != 0 && value == previous
}
