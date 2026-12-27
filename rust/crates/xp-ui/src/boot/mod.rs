#![deny(unsafe_code)]
//! Boot, sleep and image screen policy. Storage and decoding remain borrowed resources.
pub mod ffi;
pub mod view;
use crate::model::*;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct SleepPlan {
    pub route: u8,
    pub fallback: u8,
    pub preserve_frame: u8,
    pub invert_frame: u8,
    pub normalize_polarity: u8,
    pub dark_default: u8,
    pub release_fonts: u8,
    pub overlay_cover: u8,
}
#[repr(u8)]
pub enum SleepRoute {
    Default,
    Custom,
    Cover,
    Overlay,
    Blank,
    Quick,
}
pub fn sleep_plan(mode: u8, timeout: bool, quick: bool, reader: bool, inverted: bool) -> SleepPlan {
    use SleepRoute::*;
    if mode == 6 || timeout && quick {
        return SleepPlan {
            route: Quick as u8,
            ..SleepPlan::default()
        };
    }
    let overlay = mode == 7 || mode == 8;
    let route = match mode {
        2 => Custom,
        3 | 8 => Cover,
        4 => {
            if reader {
                Cover
            } else {
                Custom
            }
        }
        5 => Blank,
        7 => Overlay,
        _ => Default,
    };
    SleepPlan {
        route: route as u8,
        fallback: match mode {
            4 => Custom as u8,
            8 => Overlay as u8,
            _ => Default as u8,
        },
        preserve_frame: overlay as u8,
        invert_frame: (overlay && inverted) as u8,
        normalize_polarity: 1,
        dark_default: (mode != 1) as u8,
        release_fonts: overlay as u8,
        overlay_cover: (mode == 8) as u8,
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageState {
    pub selected: i32,
    pub count: i32,
    pub can_set_cover: u8,
    pub reserved: [u8; 3],
}
pub fn interest(crash: bool) -> Interest {
    if crash {
        Interest {
            pressed: BACK,
            touch_flags: TOUCH_RELEASED,
            ..Interest::default()
        }
    } else {
        Interest {
            released: BACK | CONFIRM | LEFT | RIGHT | UP | DOWN,
            swipes: (1 << SWIPE_LEFT) | (1 << SWIPE_RIGHT),
            ..Interest::default()
        }
    }
}
pub fn crash_update(i: &Input) -> Effect {
    Effect {
        kind: if i.pressed & BACK != 0 || i.action == 1 {
            EffectKind::Cancel as u8
        } else {
            0
        },
        ..Effect::default()
    }
}
pub fn image_interest(now: u32, long_press: bool) -> Interest {
    Interest {
        deadline_enabled: long_press as u8,
        deadline_ms: if long_press { now } else { 0 },
        ..interest(false)
    }
}

#[repr(C)]
#[derive(Default)]
pub struct ImageRetry {
    pub index: i32,
    pub current: u8,
    pub cover: u8,
    pub committed: u8,
}

#[repr(i32)]
pub enum ImageAction {
    OpenSibling,
    SelectSibling,
    Reload,
    ConfirmCover,
    RetryCover,
}

impl ImageAction {
    fn effect(self) -> Effect {
        let kind = match self {
            Self::ConfirmCover | Self::RetryCover => EffectKind::Activate,
            Self::OpenSibling | Self::SelectSibling | Self::Reload => EffectKind::Scroll,
        };
        Effect {
            kind: kind as u8,
            value: self as i32,
            ..Effect::default()
        }
    }

    fn scroll(selected: i32, retry: Option<&ImageRetry>) -> Self {
        match retry {
            Some(r) if r.committed != 0 => Self::SelectSibling,
            Some(r) if selected < 0 || selected == r.index => Self::Reload,
            _ => Self::OpenSibling,
        }
    }
}

pub fn image_update(
    s: &mut ImageState,
    i: &Input,
    long_press: bool,
    mut retry: Option<&mut ImageRetry>,
) -> Effect {
    if let Some(r) = retry
        .as_deref_mut()
        .filter(|r| r.cover != 0 || r.current != 0)
    {
        if i.released == 0 && i.touch_flags & TOUCH_RELEASED == 0 && i.swipe == 0 {
            return Effect::default();
        }
        if r.cover != 0 {
            // Cover retry is consumed only after the publication gate accepts the effect.
            return ImageAction::RetryCover.effect();
        }
        s.selected = r.index;
        r.current = 0;
        return ImageAction::scroll(s.selected, Some(r)).effect();
    }
    if i.released & BACK != 0 {
        return Effect {
            kind: EffectKind::Cancel as u8,
            ..Effect::default()
        };
    }
    let delta = match i.swipe {
        SWIPE_LEFT => 1,
        SWIPE_RIGHT => -1,
        _ => {
            if i.released & CONFIRM != 0 || long_press || i.action == 1 {
                return if s.can_set_cover != 0 {
                    ImageAction::ConfirmCover.effect()
                } else {
                    Effect::default()
                };
            }
            if i.released & (LEFT | UP) != 0 {
                -1
            } else if i.released & (RIGHT | DOWN) != 0 {
                1
            } else {
                0
            }
        }
    };
    let next = s.selected.saturating_add(delta);
    if delta != 0 && s.selected >= 0 && s.count > 1 && next >= 0 && next < s.count {
        s.selected = next;
        return ImageAction::scroll(next, retry.as_deref()).effect();
    }
    Effect::default()
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XtcState {
    pub page: u32,
}
impl XtcState {
    pub fn turn(&mut self, count: u32, amount: i32, skip: bool) -> bool {
        let next = if skip {
            // The reader admits its one-past-last sentinel for the end-of-book menu.
            {
                let mut page = (self.page as i32).wrapping_add(amount);
                if page < 0 {
                    page = 0;
                }
                if page > count as i32 {
                    page = count as i32;
                }
                page as u32
            }
        } else if amount > 0 && self.page < count {
            self.page + 1
        } else if amount < 0 && self.page > 0 {
            self.page - 1
        } else {
            self.page
        };
        let changed = next != self.page;
        self.page = next;
        changed
    }
    pub fn restore(&mut self, count: u32, from_end: bool) {
        if from_end {
            self.page = count.saturating_sub(1);
        } else if self.page >= count && count > 0 {
            self.page = count - 1;
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub crop_x: f32,
    pub crop_y: f32,
}
fn round(value: f32) -> i32 {
    let integer = value as i32;
    let fraction = value - integer as f32;
    if fraction >= 0.5 {
        integer + 1
    } else if fraction <= -0.5 {
        integer - 1
    } else {
        integer
    }
}

pub fn placement(w: i32, h: i32, sw: i32, sh: i32, crop: bool) -> Placement {
    let mut p = Placement::default();
    if w <= 0 || h <= 0 || sw <= 0 || sh <= 0 {
        return p;
    }
    if w > sw || h > sh {
        let mut ratio = w as f32 / h as f32;
        let screen = sw as f32 / sh as f32;
        if ratio > screen {
            if crop {
                p.crop_x = 1.0 - screen / ratio;
                ratio = (1.0 - p.crop_x) * w as f32 / h as f32;
            }
            p.y = round((sh as f32 - sw as f32 / ratio) / 2.0);
        } else {
            if crop {
                p.crop_y = 1.0 - ratio / screen;
                ratio = w as f32 / ((1.0 - p.crop_y) * h as f32);
            }
            p.x = round((sw as f32 - sh as f32 * ratio) / 2.0);
        }
    } else {
        p.x = (sw - w) / 2;
        p.y = (sh - h) / 2;
    }
    p
}

/// Draw decoded XTC page bytes into the caller's current strip without allocating.
pub fn xtc_pixels(
    target: &xp_core::glyph::GlyphTarget,
    frame: &mut [u8],
    data: &[u8],
    size: [u16; 2],
    depth: u8,
    pass: u8,
    outside: &mut dyn FnMut(i32, i32, bool),
) -> bool {
    let w = usize::from(size[0]);
    let h = usize::from(size[1]);
    let plane = w * h.div_ceil(8);
    let needed = if depth == 2 {
        plane * 2
    } else {
        w.div_ceil(8) * h
    };
    if w == 0 || h == 0 || data.len() < needed || pass > 2 {
        return false;
    }
    xtc_region(
        target,
        frame,
        |i| data[i],
        w,
        h,
        depth,
        pass,
        0..w,
        0..h,
        outside,
    )
}

/// Paint the part of a validated packed page that intersects a physical band.
pub fn xtc_band(
    t: &xp_core::glyph::GlyphTarget,
    frame: &mut [u8],
    byte: impl Fn(usize) -> u8,
    size: [u16; 2],
    depth: u8,
    pass: u8,
) -> bool {
    let first = t.origin_y as usize;
    let end = first + t.rows as usize;
    let height = t.height as usize;
    let (w, h) = (usize::from(size[0]), usize::from(size[1]));
    let vertical = t.orientation & 1 == 0;
    let panel = if vertical {
        [t.height, t.width]
    } else {
        [t.width, t.height]
    };
    let plane = w * h.div_ceil(8);
    let mask = |i| {
        let a = byte(i);
        if depth != 2 {
            !a
        } else {
            let b = byte(plane + i);
            match pass {
                0 => a | b,
                1 => !a & b,
                2 => a ^ b,
                _ => 0,
            }
        }
    };
    if [w as i32, h as i32] == panel
        && w.is_multiple_of(8)
        && h.is_multiple_of(8)
        && t.clip.left <= 0
        && t.clip.top <= 0
        && t.clip.right >= panel[0]
        && t.clip.bottom >= panel[1]
        && t.scanning == 0
        && t.valid()
        && frame.len() >= t.buffer_len as usize
    {
        // XTH columns run right to left. Treat each plane as a row-major
        // bitmap already rotated a quarter turn relative to XTG.
        let orientation = if depth == 2 {
            (t.orientation + 3) & 3
        } else {
            t.orientation
        };
        let source_stride = if depth == 2 { h / 8 } else { w / 8 };
        xtc_bytes(
            t,
            frame,
            orientation,
            source_stride,
            depth != 2 || pass == 0,
            mask,
        );
        return true;
    }
    let Some(mut surface) = xp_core::glyph::Surface::new(t, frame) else {
        return false;
    };
    if t.scanning != 0 {
        return true;
    }
    // XTH packs y down each column, XTG packs x across each row. Read
    // each packed byte once per band, retaining the source page stride.
    let (lines, pixels) = if depth == 2 { (w, h) } else { (h, w) };
    let stride = pixels.div_ceil(8);
    let band = if t.orientation < 2 {
        height - end..height - first
    } else {
        first..end
    };
    let (lines, pixels) = if vertical == (depth == 2) {
        (band.start..band.end.min(lines), 0..pixels)
    } else {
        (0..lines, band.start..band.end.min(pixels))
    };
    for line in lines {
        let row = if depth == 2 { w - 1 - line } else { line };
        for group in pixels.start / 8..pixels.end.div_ceil(8) {
            let bits = mask(row * stride + group);
            for pos in (group * 8).max(pixels.start)..(group * 8 + 8).min(pixels.end) {
                if bits & (0x80 >> (pos % 8)) != 0 {
                    let (x, y) = if depth == 2 { (line, pos) } else { (pos, line) };
                    surface.pixel(x as i32, y as i32, depth != 2 || pass == 0);
                }
            }
        }
    }
    true
}

#[inline(never)]
#[optimize(speed)]
fn xtc_bytes(
    t: &xp_core::glyph::GlyphTarget,
    frame: &mut [u8],
    orientation: u8,
    source_stride: usize,
    clear: bool,
    mask: impl Fn(usize) -> u8,
) {
    let width = t.width as usize;
    let height = t.height as usize;
    let pitch = t.stride as usize;
    let first = t.origin_y as usize;
    let end = first + t.rows as usize;
    let write = |dest: &mut u8, bits: u8| {
        if clear {
            *dest &= !bits;
        } else {
            *dest |= bits;
        }
    };
    if orientation & 1 != 0 {
        for y in first..end {
            let dest = &mut frame[(y - first) * pitch..][..width / 8];
            if orientation == 3 {
                for (x, out) in dest.iter_mut().enumerate() {
                    write(out, mask(y * source_stride + x));
                }
            } else {
                for (x, out) in dest.iter_mut().rev().enumerate() {
                    write(
                        out,
                        mask((height - 1 - y) * source_stride + x).reverse_bits(),
                    );
                }
            }
        }
        return;
    }
    for group in first / 8..end.div_ceil(8) {
        let column = if orientation == 0 {
            height / 8 - 1 - group
        } else {
            group
        };
        for x in 0..width / 8 {
            let row = if orientation == 0 {
                x
            } else {
                width / 8 - 1 - x
            };
            let mut tile = 0u64;
            for dy in 0..8 {
                tile = (tile << 8) | u64::from(mask((row * 8 + dy) * source_stride + column));
            }
            // Transpose eight source bytes. Each resulting byte covers one physical row.
            for (shift, bits) in [
                (7, 0x00aa00aa00aa00aa),
                (14, 0x0000cccc0000cccc),
                (28, 0x00000000f0f0f0f0),
            ] {
                let swap = (tile ^ (tile >> shift)) & bits;
                tile ^= swap ^ (swap << shift);
            }
            let bytes = tile.to_be_bytes();
            for y in first.max(group * 8)..end.min(group * 8 + 8) {
                let bits = if orientation == 0 {
                    bytes[7 - y % 8]
                } else {
                    bytes[y % 8].reverse_bits()
                };
                write(&mut frame[(y - first) * pitch + x], bits);
            }
        }
    }
}

/// Paint a logical rectangle from a validated XTC page. The packed bytes can
/// occupy multiple resident allocations on the reader.
#[allow(clippy::too_many_arguments)]
fn xtc_region(
    target: &xp_core::glyph::GlyphTarget,
    frame: &mut [u8],
    byte: impl Fn(usize) -> u8,
    w: usize,
    h: usize,
    depth: u8,
    pass: u8,
    xs: core::ops::Range<usize>,
    ys: core::ops::Range<usize>,
    outside: &mut dyn FnMut(i32, i32, bool),
) -> bool {
    let plane = w * h.div_ceil(8);
    let Some(mut surface) = xp_core::glyph::Surface::new(target, frame) else {
        return false;
    };
    let (logical_w, logical_h) = if target.orientation & 1 == 0 {
        (target.height, target.width)
    } else {
        (target.width, target.height)
    };
    let mut draw = |x: i32, y: i32, black: bool| {
        if x >= target.clip.left
            && x < target.clip.right
            && y >= target.clip.top
            && y < target.clip.bottom
        {
            if x >= logical_w || y >= logical_h {
                outside(x, y, black);
            } else if target.scanning == 0 {
                surface.pixel(x, y, black);
            }
        }
    };
    for y in ys {
        for x in xs.clone() {
            if depth == 2 {
                let offset = (w - 1 - x) * h.div_ceil(8) + y / 8;
                let bit = 7 - y % 8;
                let value = ((byte(offset) >> bit) & 1) * 2 + ((byte(plane + offset) >> bit) & 1);
                let write = match pass {
                    0 => value >= 1,
                    1 => value == 1,
                    2 => value == 1 || value == 2,
                    _ => false,
                };
                if write {
                    draw(x as i32, y as i32, pass == 0);
                }
            } else if byte(y * w.div_ceil(8) + x / 8) & (1 << (7 - x % 8)) == 0 {
                draw(x as i32, y as i32, true);
            }
        }
    }
    true
}

pub fn image_hints(s: &ImageState) -> u8 {
    (s.can_set_cover != 0) as u8
        | (((s.count > 1 && s.selected > 0) as u8) << 1)
        | (((s.count > 1 && s.selected != -1 && s.selected < s.count - 1) as u8) << 2)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::count_allocations;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XtcOverlay {
    pub clear: crate::scene::Rect,
    pub padding_bottom: i32,
    pub draw: u8,
    pub reserved: [u8; 3],
}
pub fn xtc_overlay(
    sw: i16,
    sh: i16,
    top: i16,
    bottom: i16,
    height: i16,
    mode: u8,
    position: u8,
) -> XtcOverlay {
    // Settings: 0 hides, 1 is bottom, 2 is top. Position uses 0=bottom, 1=top.
    if !((mode == 1 && position == 0) || (mode == 2 && position == 1)) || height <= 0 {
        return XtcOverlay::default();
    }
    let y = if position == 0 {
        (i32::from(sh) - i32::from(bottom) - i32::from(height) - 4).max(0)
    } else {
        i32::from(top)
    };
    let h = if position == 0 {
        i32::from(sh) - i32::from(bottom) - y
    } else {
        i32::from(height) + 4
    };
    XtcOverlay {
        clear: crate::scene::Rect {
            x: 0,
            y: y as i16,
            w: sw,
            h: h.max(0) as i16,
        },
        padding_bottom: if position == 0 {
            0
        } else {
            i32::from(sh) - i32::from(height) - i32::from(bottom) - i32::from(top) - 4
        },
        draw: 1,
        reserved: [0; 3],
    }
}

pub mod sleep;
