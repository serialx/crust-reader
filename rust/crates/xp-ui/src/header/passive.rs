//! Passive Home and list headers. The SDK line and ink metrics are frozen before clipping.
#![forbid(unsafe_code)]

use super::{CompactInk, Metrics};
use crate::{
    network::wifi_resources::{text, SmallZ},
    scene::{Command, Kind, Rect},
    theme::Theme,
};

/// Only the dimensions of the measured labels cross the renderer boundary.
#[repr(C)]
#[derive(Default)]
pub struct Measured {
    pub rect: Rect,
    pub title_font: i32,
    pub label_font: i32,
    pub generation: u32,
    pub left: i16,
    pub right: i16,
    pub corner: i16,
    pub offset: i16,
    pub drop: i16,
    pub line: i16,
    pub title_ink: Rect,
    pub clock_ink: Rect,
    pub percent_ink: Rect,
    pub trailing_width: i16,
    pub label_line: i16,
    pub screen: Rect,
    pub min_touch: i16,
    pub orientation: u8,
    pub show_percent: bool,
    pub touch: bool,
    pub clock_enabled: bool,
    pub twelve_hour: bool,
}

pub struct Content {
    pub theme: Theme,
    pub title: bool,
    pub trailing: bool,
    pub back: bool,
    pub search: bool,
    pub library: bool,
    pub refresh: bool,
    pub clock: bool,
}

/// The recorder owns this scratch. Empty rectangles need no paint.
#[derive(Default)]
pub struct Layout {
    pub panel: Command,
    pub rule: Command,
    pub back: Rect,
    pub search: Rect,
    pub refresh: Rect,
    pub trailing: Command,
    pub title: Command,
    pub level: Command,
    pub clock: Command,
    x: i16,
    y: i16,
}

fn shape(rect: Rect, white: bool, stroke: bool) -> Command {
    Command {
        rect,
        kind: if stroke { Kind::Stroke } else { Kind::Fill } as u8,
        width: u8::from(stroke),
        corners: 15,
        paint: u8::from(white),
        ..Default::default()
    }
}

fn rect(x: i16, y: i16, w: i16, h: i16) -> Rect {
    Rect { x, y, w, h }
}

impl Measured {
    #[inline(never)]
    pub fn prepare(&self, c: &Content, out: &mut Layout) {
        let t = c.theme;
        let metrics = Metrics {
            left: self.left,
            right: self.right,
            corner: self.corner,
            offset: self.offset,
            top: t.top_padding(),
            height: t.header_height(),
            content_strip: t.battery_bar_height(),
            padding: t.header_side_padding(),
            align: t.header_title_align() as u8,
        };
        let band = metrics.band(self.rect, self.drop);
        let r = band.rect;
        let panel = rect(self.rect.x, r.y, self.rect.w, r.h);
        out.panel = shape(panel, true, false);
        let rule = t.header_underline_size();
        if c.title && rule > 0 {
            out.rule = shape(rect(panel.x, r.y + r.h - rule, panel.w, rule), false, false);
        }

        let compact = (band.compact && c.clock).then_some(CompactInk {
            clock_height: self.clock_ink.h,
            title_top: self.title_ink.y,
            title_height: self.title_ink.h,
        });
        let back = c.back && (c.library || (c.title && self.touch));
        let battery = 18
            + if self.show_percent {
                self.percent_ink.w + 4
            } else {
                0
            };
        let mut title = band.title(self.line, battery, back, compact);
        if c.search {
            let actions = band.actions(&mut title, c.refresh);
            out.search = actions.primary;
            out.refresh = actions.adjacent.unwrap_or_default();
        }
        if back {
            out.back = band.back();
        }
        let label = |rect, align| Command {
            rect,
            font: self.label_font,
            max_lines: 1,
            align,
            ..Default::default()
        };
        if c.title {
            if c.trailing {
                let bounds =
                    band.right_label(&mut title, self.line, self.trailing_width, self.label_line);
                out.trailing = label(bounds, 0);
            }
            out.title = Command {
                kind: Kind::TextHandle as u8,
                style: 1,
                font: self.title_font,
                ..label(title, t.header_title_align() as u8)
            };
        }

        let x = r.x + r.w - band.edge;
        let y = r.y + 4;
        out.x = x;
        out.y = y;
        let status = |x, top, height, ink: Rect| {
            rect(
                x,
                top + (height - ink.h) / 2 - ink.y,
                ink.w,
                self.label_line,
            )
        };
        if self.show_percent {
            out.level = label(status(x - battery, y, 12, self.percent_ink), 2);
        }
        if self.clock_ink.w > 0 {
            out.clock = label(status(r.x + band.edge, r.y, 20, self.clock_ink), 0);
        }
    }
}

impl Layout {
    /// A definition is admitted only if the title cannot overlap the live
    /// status strip. Its usable width must be independent of the sample.
    pub fn detached(&self, facts: &Measured) -> Option<(Rect, i16)> {
        let mut r = self.panel.rect;
        let title = self.title.rect;
        if (title.h - facts.line) / 2 + title.y - r.y < 20 {
            return None;
        }
        r.x += facts.left;
        r.w -= facts.left + facts.right;
        Some((r, r.x + r.w - self.x))
    }

    /// The status alphabet can populate the SD font cache. Fit a detached
    /// page counter with the width measured after that alphabet is ready.
    pub fn page_label(&mut self, facts: &Measured, width: i16) {
        // A sleep copy can prepare the same page again after dropping its pixels.
        if self.trailing.rect.h != 0 {
            return;
        }
        let rect = super::Band::reserve_label(
            &mut self.title.rect,
            facts.line,
            width,
            facts.label_line,
            self.title.align == 1,
        );
        // Already measured to its exact extent. Emit at the saved origin.
        self.trailing = Command {
            rect,
            font: facts.label_font,
            ..Default::default()
        };
    }

    /// A Library frame publishes enabled controls in the same order it drew them.
    pub fn hits(&self, facts: &Measured, mut publish: impl FnMut(u8, Rect)) {
        for (action, area) in [(6, self.back), (4, self.search), (5, self.refresh)] {
            if area.w > 0 {
                publish(action, touch_rect(area, facts.screen, facts.min_touch));
            }
        }
    }

    #[inline(never)]
    pub fn battery(
        &self,
        percent: u16,
        charging: bool,
        recorded: bool,
        mut emit: impl FnMut(Command),
    ) -> Option<Rect> {
        let (x, y) = (self.x, self.y);
        emit(shape(rect(x - 18, y, 16, 12), false, true));
        emit(shape(rect(x - 2, y + 3, 2, 6), false, false));
        let fill = (percent.min(100) * 12 / 100) as i16;
        let fill = if charging { fill.max(10) } else { fill };
        if fill > 0 {
            emit(shape(rect(x - 16, y + 2, fill, 8), false, false));
        }
        if charging && recorded {
            return Some(rect(x - 13, y + 2, 5, 8));
        }
        if charging {
            for (row, bits) in super::BOLT.into_iter().enumerate() {
                for col in 0..5 {
                    if bits & (128 >> col) != 0 {
                        emit(shape(
                            rect(x - 13 + col, y + 2 + row as i16, 1, 1),
                            true,
                            false,
                        ));
                    }
                }
            }
        }
        None
    }
}

/// Reuse only a saved nonempty prefix of this title in the same font generation.
#[inline(never)]
pub fn home_title<'a>(
    line: &'a mut SmallZ,
    mut cut: Option<&mut Command>,
    cmd: &Command,
    generation: u32,
    title: &'a [u8],
    mut width: impl FnMut(&[u8]) -> i32,
) -> Option<&'a [u8]> {
    let limit = cmd.rect.w as u16;
    let ellipsis = "…".as_bytes();
    if let Some(cut) = cut.as_deref_mut() {
        let n = usize::from(cut.text_len);
        cut.max_lines = 0;
        cut.radius = 0;
        cut.resource = 0;
        cut.text_len = 0;
        if n != 0
            && n < title.len()
            && cut.text_start == limit
            && cut.font == cmd.font
            && cut.style == cmd.style
            && cut.generation == generation
        {
            line.try_reserve(n + 3).ok()?;
            line.write_joined(&[&title[..n], ellipsis]).ok()?;
            cut.text_len = n as u16;
            return Some(line.as_bytes());
        }
    } else if width(title) <= i32::from(limit) {
        // A bitmap title without a saved cut can borrow the original.
        return Some(title);
    }
    line.try_reserve(title.len().checked_add(3)?).ok()?;
    text::truncate(line, title, limit.into(), |z| width(&z[..z.len() - 1])).ok()?;
    if let Some(cut) = cut {
        let bytes = line.as_bytes();
        if let Some(prefix) = bytes.strip_suffix(ellipsis) {
            if !prefix.is_empty()
                && bytes.len() <= u16::MAX as usize
                && prefix.len() < title.len()
                && title.starts_with(prefix)
                && bytes != title
            {
                cut.font = cmd.font;
                cut.style = cmd.style;
                cut.text_start = limit;
                cut.text_len = prefix.len() as u16;
            }
        }
    }
    Some(line.as_bytes())
}

// A control within twelve pixels of the bezel extends to the edge.
fn touch_rect(mut r: Rect, bounds: Rect, minimum: i16) -> Rect {
    if r.w < minimum {
        r.x -= (minimum - r.w) / 2;
        r.w = minimum;
    }
    if r.h < minimum {
        r.y -= (minimum - r.h) / 2;
        r.h = minimum;
    }
    r.x = r.x.max(bounds.x).min(bounds.x + bounds.w - r.w);
    r.y = r.y.max(bounds.y).min(bounds.y + bounds.h - r.h);
    if r.x - bounds.x < 12 {
        r.w += r.x - bounds.x;
        r.x = bounds.x;
    }
    if r.y - bounds.y < 12 {
        r.h += r.y - bounds.y;
        r.y = bounds.y;
    }
    if bounds.x + bounds.w - r.x - r.w < 12 {
        r.w = bounds.x + bounds.w - r.x;
    }
    if bounds.y + bounds.h - r.y - r.h < 12 {
        r.h = bounds.y + bounds.h - r.y;
    }
    r
}

/// The native 16-byte counter holds at most fifteen bytes and a terminator.
pub fn page_counter(buf: &mut [u8; 16], page: i32, pages: i32) -> &[u8] {
    let mut n = 0;
    if pages > 1 {
        let mut put = |b| {
            if n < 15 {
                buf[n] = b;
                n += 1;
            }
        };
        for (part, value) in [page.max(0).saturating_add(1), pages]
            .into_iter()
            .enumerate()
        {
            if part != 0 {
                put(b'/');
            }
            let mut divisor = 1;
            while divisor <= value / 10 {
                divisor *= 10;
            }
            while divisor != 0 {
                put(b'0' + (value / divisor % 10) as u8);
                divisor /= 10;
            }
        }
    }
    buf[n] = 0;
    &buf[..n]
}

/// A definition burns the sampled icon into both possible backgrounds.
pub fn battery_ink(
    x: i32,
    y: i32,
    percent: u16,
    charging: bool,
    mut fill: impl FnMut(i32, i32, i32, i32, bool),
) {
    fill(x, y, 16, 1, true);
    fill(x, y + 11, 16, 1, true);
    fill(x, y + 1, 1, 10, true);
    fill(x + 15, y + 1, 1, 10, true);
    fill(x + 16, y + 3, 2, 6, true);
    let w = i32::from(percent.min(100)) * 12 / 100;
    fill(x + 2, y + 2, if charging { w.max(10) } else { w }, 8, true);
    if charging {
        for (row, bits) in super::BOLT.into_iter().enumerate() {
            for i in 0..5 {
                if bits & (128 >> i) != 0 {
                    fill(x + 5 + i, y + 2 + row as i32, 1, 1, false);
                }
            }
        }
    }
}
