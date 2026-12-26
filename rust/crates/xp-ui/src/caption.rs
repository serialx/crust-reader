//! Geometry and fitting for one recorded caption. The renderer lends the
//! operands for one call and consumes each fitted line before the next cut.
#![forbid(unsafe_code)]

use crate::{
    network::wifi_resources::{text::truncate, Error, SmallZ},
    scene::Rect,
    theme::Theme,
};

// BuiltinFontIds.h. The host oracle compares the actual IDs for every cut.
const SMALL: i32 = -1769521860;
const UI_10: i32 = 1322569422;
const UI_12: i32 = 1831230762;

pub struct Caption {
    pub rect: Rect,
    pub theme: Theme,
    pub screen_width: i16,
}

enum Place {
    Left,
    Right,
    Center,
}

impl Caption {
    /// Labels include their terminating zero. A present empty right label
    /// reserves the gap. Help is centered on the screen, independent of x.
    #[inline(never)]
    pub fn paint(
        &self,
        label: &[u8],
        right: Option<&[u8]>,
        help: bool,
        measure: impl Fn(i32, &[u8]) -> i32,
        mut draw: impl FnMut(i32, i32, i16, i16, &[u8], &[u8]),
        rule: impl FnOnce(Rect),
    ) -> Result<(), Error> {
        let r = self.rect;
        let pad = self.theme.content_side_padding();
        let lyra = self.theme.is_lyra();
        let mut width = i32::from(r.w) - 2 * i32::from(pad);
        let mut line = |font, source: &[u8], limit, place| -> Result<i32, Error> {
            // Borrow on an exact fit. Only the overflow path needs storage.
            let mut cut = SmallZ::<crate::network::wifi_resources::Global>::new();
            let text = if limit <= 0 {
                &b"\0"[..]
            } else if measure(font, source) <= limit {
                source
            } else {
                cut.try_reserve(source.len().saturating_add(2))?;
                truncate(&mut cut, source, limit, |s| measure(font, s))?;
                cut.as_z()
            };
            let w = match place {
                Place::Left => 0,
                _ => measure(font, text),
            };
            let (x, y) = match place {
                Place::Left => (r.x + pad, r.y + if lyra { 6 } else { 0 }),
                Place::Right => (r.x + r.w - pad - w as i16, r.y + 7),
                Place::Center => (((i32::from(self.screen_width) - w) / 2) as i16, r.y),
            };
            draw(font, limit, x, y, source, text);
            Ok(w)
        };
        if help {
            line(SMALL, label, width, Place::Center)?;
            return Ok(());
        }
        if let Some(right) = right {
            let used = line(SMALL, right, width.max(0), Place::Right)?;
            width -= used + if lyra { 8 } else { 10 };
        }
        if width > 0 {
            line(if lyra { UI_10 } else { UI_12 }, label, width, Place::Left)?;
        }
        if lyra {
            rule(r);
        }
        Ok(())
    }
}
