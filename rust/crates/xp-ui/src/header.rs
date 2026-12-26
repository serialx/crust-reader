#![allow(unsafe_code)]
//! Geometry shared by buffered headers and their touch targets.
//! Coordinates include the oriented bezel insets supplied by the renderer.
use crate::scene::Rect;

#[path = "header/passive.rs"]
pub mod passive;
pub const BOLT: [u8; 8] = [0x18, 0x30, 0x60, 0xf8, 0x30, 0x60, 0xc0, 0x80];

pub fn percent_label(buf: &mut [u8; 7], mut percent: u16) -> &[u8] {
    buf[5] = b'%';
    let mut i = 5;
    loop {
        i -= 1;
        buf[i] = b'0' + (percent % 10) as u8;
        percent /= 10;
        if percent == 0 {
            return &buf[i..6];
        }
    }
}

pub const CATALOG_TITLE_BYTES: usize = 80;
const BUTTON: i16 = 48;
const STRIP: i16 = 20;

pub struct Metrics {
    pub left: i16,
    pub right: i16,
    pub corner: i16,
    pub offset: i16,
    pub top: i16,
    pub height: i16,
    pub content_strip: i16,
    pub padding: i16,
    pub align: u8,
}

pub struct Band {
    pub rect: Rect,
    pub edge: i16,
    pub compact: bool,
    centered: bool,
    pad: i16,
    title_offset: i16,
    action_y: i16,
}

pub struct CompactInk {
    pub clock_height: i16,
    pub title_top: i16,
    pub title_height: i16,
}

pub struct Actions {
    pub primary: Rect,
    pub adjacent: Option<Rect>,
}

impl Metrics {
    pub fn band(self, r: Rect, optical_drop: i16) -> Band {
        // Move the top of the status strip while keeping the bottom of the band fixed.
        let shift = 10 - self.top;
        let y = r.y + self.offset + shift;
        let edge = 22 + (self.corner - self.left.min(self.right)).max(0);
        let short = r.h < self.height;
        let compact = short && self.align == 0;
        Band {
            rect: Rect {
                x: r.x + self.left,
                y,
                w: r.w - self.left - self.right,
                h: r.y + r.h - y,
            },
            edge,
            compact,
            centered: self.align == 1,
            pad: if compact { edge } else { self.padding },
            title_offset: if short {
                0
            } else {
                self.content_strip / 2 + (self.offset - shift) / 2
            },
            action_y: y
                + self.content_strip
                + (self.height - self.content_strip - BUTTON) / 2
                + optical_drop
                - shift,
        }
    }
}

impl Band {
    fn button(&self, x: i16) -> Rect {
        Rect {
            x,
            y: self.action_y,
            w: BUTTON,
            h: BUTTON,
        }
    }

    pub fn back(&self) -> Rect {
        self.button(self.rect.x + 4)
    }

    pub fn clock_top(&self, ink_height: i16) -> i16 {
        self.rect.y + (STRIP - ink_height) / 2
    }

    pub fn title(
        &self,
        line: i16,
        battery_width: i16,
        back: bool,
        ink: Option<CompactInk>,
    ) -> Rect {
        let r = self.rect;
        let middle = (r.h - line) / 2;
        let mut offset = self.title_offset;
        if let Some(ink) = ink.filter(|_| self.compact) {
            let desired = (self.clock_top(ink.clock_height) + ink.clock_height + 12)
                .min(r.y + r.h - ink.title_height - 6);
            offset = (desired - r.y - middle - ink.title_top).max(0);
        }
        // The 32px icon's ink replaces the left padding. A centered title keeps both insets.
        let x = r.x
            + if back && !self.centered {
                self.pad.max(50)
            } else {
                self.pad
            };
        let reserve = if middle + offset < STRIP {
            battery_width + 8
        } else {
            0
        };
        Rect {
            x,
            y: r.y + offset,
            w: r.x + r.w - self.pad - x - reserve,
            h: r.h,
        }
    }

    /// Version and count labels share the bottom of the title line.
    pub fn right_label(&self, title: &mut Rect, line: i16, w: i16, h: i16) -> Rect {
        Self::reserve_label(title, line, w, h, self.centered)
    }

    fn reserve_label(title: &mut Rect, line: i16, w: i16, h: i16, centered: bool) -> Rect {
        let label = Rect {
            x: title.x + title.w - w,
            y: title.y + (title.h - line) / 2 + line - h,
            w,
            h,
        };
        let used = w + 6;
        title.w -= used;
        if centered {
            title.x += used;
            title.w -= used;
        }
        label
    }

    /// Icon actions use the band edge even when the title shares the battery strip.
    pub fn actions(&self, title: &mut Rect, adjacent: bool) -> Actions {
        let primary = self.button(self.rect.x + self.rect.w - 12 - BUTTON);
        let adjacent = adjacent.then(|| self.button(primary.x - 4 - BUTTON));
        if !self.centered {
            title.w -= BUTTON + 8 + if adjacent.is_some() { BUTTON + 4 } else { 0 };
        }
        Actions { primary, adjacent }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i16, y: i16, w: i16, h: i16) -> Rect {
        Rect { x, y, w, h }
    }

    fn band(align: u8, height: i16) -> Band {
        Metrics {
            left: 8,
            right: 12,
            corner: 16,
            offset: 2,
            top: 6,
            height: 84,
            content_strip: 20,
            padding: 10,
            align,
        }
        .band(
            Rect {
                x: 3,
                y: 6,
                w: 320,
                h: height,
            },
            3,
        )
    }

    #[test]
    fn actions_anchor_to_the_bezel_and_share_the_optical_offset() {
        let left = band(0, 84);
        assert_eq!(left.back(), rect(15, 39, 48, 48));
        let mut bounds = left.title(24, 50, true, None);
        assert_eq!(bounds, rect(61, 21, 240, 78));
        let actions = left.actions(&mut bounds, true);
        assert_eq!(actions.primary, rect(251, 39, 48, 48));
        assert_eq!(actions.adjacent, Some(rect(199, 39, 48, 48)));
        assert_eq!(bounds.w, 132);

        let centered = band(1, 84);
        let mut title = centered.title(24, 50, true, None);
        let full = title;
        assert_eq!(centered.actions(&mut title, false).adjacent, None);
        assert_eq!(full, title);
        assert_eq!(title, rect(21, 21, 280, 78));
        let mut single = left.title(24, 50, false, None);
        left.actions(&mut single, false);
        assert_eq!(single.w, 224);
    }

    #[test]
    fn right_label_reserves_even_an_empty_count_and_aligns_line_bottoms() {
        let centered = band(1, 84);
        let mut bounds = centered.title(24, 50, false, None);
        let version = centered.right_label(&mut bounds, 24, 75, 16);
        assert_eq!(version, rect(226, 56, 75, 16));
        assert_eq!(bounds, rect(102, 21, 118, 78));
        let left = band(0, 84);
        let mut bounds = left.title(24, 50, false, None);
        left.right_label(&mut bounds, 24, 0, 16);
        assert_eq!(bounds.w, 274);
    }

    #[test]
    fn compact_clock_gap_stops_six_pixels_above_the_band_bottom() {
        let short = band(0, 48);
        assert_eq!(short.edge, 30);
        let plain = short.title(24, 50, false, None);
        assert_eq!(plain, rect(41, 12, 182, 42));
        let ink = CompactInk {
            clock_height: 12,
            title_top: 3,
            title_height: 14,
        };
        let adjusted = short.title(24, 50, false, Some(ink));
        assert_eq!(adjusted.y + 9 + 3 + 14, 54 - 6);
        assert_eq!(adjusted.w, 182);
    }

    #[test]
    fn settings_title_fits_the_buffer_for_every_language() {
        for language in 0..xp_core::i18n::LANGUAGE_COUNT {
            let value = xp_core::i18n::get(language, xp_core::i18n::ids::STR_SETTINGS_TITLE);
            let title = unsafe { core::ffi::CStr::from_ptr(value) };
            assert!(title.to_bytes_with_nul().len() + 3 <= CATALOG_TITLE_BYTES);
        }
    }
}
