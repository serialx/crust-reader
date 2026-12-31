#![forbid(unsafe_code)]
//! Files has no caption or message. The renderer loans up to three measured
//! headline runs, already wrapped and ellipsized by the current body font.
//! Reuse the caller's popup arena. Its commands never replace list scratch.
use xp_ui::{
    scene::{Arena, Command, Error, Interaction, Kind, Rect},
    utility::Layout,
};

pub struct Options<'a> {
    pub headline: &'a [(&'a [u8], i16)],
    pub labels: &'a [&'a [u8]],
    pub first: usize,
    pub selection: usize,
}

fn hit_axis(start: i16, length: i16, origin: i16, extent: i16, min: i16) -> (i16, i16) {
    let size = length.max(min).min(extent);
    let mut pos = (start - (size - length) / 2).clamp(origin, origin + extent - size);
    let mut end = pos + size;
    if pos - origin < 12 {
        pos = origin
    }
    if origin + extent - end < 12 {
        end = origin + extent
    }
    (pos, end - pos)
}

impl Options<'_> {
    pub fn build(&self, a: &mut Arena<'_>, l: &Layout, line: i16) -> Result<(), Error> {
        let count = self.labels.len();
        let safe = l.safe;
        let pad = l.popup_padding;
        let gap = l.popup_gap;
        let margin = l.popup_side_margin;
        if !(2..=3).contains(&count)
            || self.selection >= count
            || self.headline.len() > 3
            || !(1..=512).contains(&line)
            || [pad, gap, margin, l.selection_padding, l.min_touch]
                .iter()
                .any(|v| !(0..=512).contains(v))
            || [l.screen, safe].iter().any(|r| {
                r.w <= 0
                    || r.h <= 0
                    || r.w > 8192
                    || r.h > 8192
                    || r.x < 0
                    || r.y < 0
                    || r.x > 8192
                    || r.y > 8192
            })
        {
            return Err(Error::Invalid);
        }
        let w = (safe.w * 3 / 4).min(safe.w - margin * 2);
        let inner = w - 2 * pad;
        let step = line + 2 * l.selection_padding + gap;
        let header = if self.headline.is_empty() {
            0
        } else {
            line * self.headline.len() as i16 + gap
        };
        let base = 2 * pad + header;
        let visible = ((safe.h - 2 * margin - base) / step).clamp(1, count as i16) as usize;
        let h = base + step * visible as i16;
        if inner <= 8 || h > safe.h || self.first > count - visible || step - gap <= 4 {
            return Err(Error::Invalid);
        }
        let card = Rect {
            x: safe.x + (safe.w - w) / 2,
            y: safe.y + (safe.h - h) / 2,
            w,
            h,
        };
        a.hit(Interaction {
            rect: card,
            action: 2,
            generation: 1,
            inputs: 1,
            ..Interaction::default()
        })?;
        let shape = |rect, paint, radius| Command {
            rect,
            paint,
            radius,
            corners: 15,
            ..Command::default()
        };
        a.push(shape(card, 1, l.popup_radius))?;
        if l.popup_border != 0 {
            a.push(Command {
                kind: Kind::Stroke as u8,
                width: l.popup_border,
                ..shape(card, 0, l.popup_radius)
            })?;
        }
        let text = Command {
            font: l.body_font,
            max_lines: 1,
            ..Command::default()
        };
        for (i, &(bytes, width)) in self.headline.iter().enumerate() {
            if !(0..=inner).contains(&width) {
                return Err(Error::Invalid);
            }
            let rect = Rect {
                x: card.x + pad + (inner - width) / 2,
                y: card.y + pad + i as i16 * line,
                w: width,
                h: line,
            };
            a.text(Command { rect, ..text }, bytes)?;
        }
        let top = card.y + pad + header + gap;
        let radius = if l.selection == 0 { l.row_radius } else { 0 };
        for i in 0..visible {
            let index = self.first + i;
            let row = Rect {
                x: card.x + pad,
                y: top + i as i16 * step,
                w: inner,
                h: step - gap,
            };
            let (x, w) = hit_axis(row.x, row.w, l.screen.x, l.screen.w, l.min_touch);
            let (y, h) = hit_axis(row.y, row.h, l.screen.y, l.screen.h, l.min_touch);
            a.hit(Interaction {
                rect: Rect { x, y, w, h },
                action: 1,
                value: index as i32,
                generation: 1,
                inputs: 1,
                flags: 0,
            })?;
            let selected = index == self.selection;
            let invert = selected && radius != 0;
            a.push(shape(
                row,
                if invert {
                    0
                } else if selected {
                    2
                } else {
                    1
                },
                radius,
            ))?;
            let rect = Rect {
                x: row.x + 4,
                y: row.y + 2,
                w: row.w - 8,
                h: row.h - 4,
            };
            a.text(
                Command {
                    rect,
                    paint: u8::from(invert),
                    align: 1,
                    ..text
                },
                self.labels[index],
            )?;
        }
        if visible < count {
            let track = Rect {
                x: card.x + w - pad / 2 - 2,
                y: top,
                w: 4,
                h: visible as i16 * step - gap,
            };
            let height = (track.h * visible as i16 / count as i16).max(4);
            let offset = (track.h - height) * self.first as i16 / (count - visible) as i16;
            a.push(shape(track, 2, 0))?;
            a.push(shape(
                Rect {
                    y: top + offset,
                    h: height,
                    ..track
                },
                0,
                0,
            ))?;
        }
        Ok(())
    }
}
