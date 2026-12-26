#![allow(unsafe_code)]
//! Allocation-free selection spans. Keep the original shaped glyphs intact.
use super::selection::{Layout, Painted, State, Word};
use crate::{
    draw,
    scene::{Command, Error, Kind, Rect},
};
use core::slice;
use xp_core::{glyph::GlyphTarget, strip::Strip};

pub fn incremental(state: &State, words: &[Word], layout: &Layout, old: &Painted) -> u8 {
    if layout.touch != 0
        || old.valid == 0
        || old.page != state.page
        || old.selected < 0
        || old.selected as usize >= words.len()
    {
        return 0;
    }
    if state.offsets(words, layout) != (old.offset_x, old.offset_y) {
        return 0;
    }
    if state.range_start < 0 && old.range_start < 0 {
        return if state.selected == old.selected { 4 } else { 1 };
    }
    if state.range_start >= 0
        && old.range_start < 0
        && state.range_start == state.selected
        && state.selected == old.selected
    {
        return 2;
    }
    if state.range_start >= 0 && old.range_start == state.range_start {
        if state.selected == old.selected {
            return 4;
        }
        let indices = [
            state.range_start.min(old.selected),
            state.range_start.max(old.selected),
            state.range_start.min(state.selected),
            state.range_start.max(state.selected),
        ];
        if indices.iter().all(|&i| {
            words
                .get(i as usize)
                .is_some_and(|w| i32::from(w.pageOffset) == state.page)
        }) {
            return 3;
        }
    }
    0
}
struct Painter<'a> {
    target: &'a GlyphTarget,
    words: &'a [Word],
    x: i32,
    y: i32,
}
impl Painter<'_> {
    fn geometry(&mut self, r: Rect, paint: u8, stroke: bool) {
        let t = self.target;
        let target = GlyphTarget {
            buffer: t.buffer,
            buffer_len: t.buffer_len,
            width: t.width,
            height: t.height,
            stride: t.stride,
            origin_y: t.origin_y,
            rows: t.rows,
            clip: t.clip,
            orientation: t.orientation,
            plane: t.plane,
            absolute: t.absolute,
            strip: t.strip,
            scanning: t.scanning,
        };
        // Entry validated this descriptor. No byte loan survives the glyph leaf.
        let bytes = unsafe { slice::from_raw_parts_mut(t.buffer, t.buffer_len as usize) };
        if let Some(mut band) = Strip::new(target, bytes) {
            if !stroke {
                band.surface()
                    .highlight(r.x.into(), r.y.into(), r.w.into(), r.h.into());
                return;
            }
            draw::geometry(
                &mut band,
                &Command {
                    rect: r,
                    kind: if stroke { Kind::Stroke } else { Kind::Fill } as u8,
                    paint,
                    width: 1,
                    ..Command::default()
                },
            );
        }
    }
    fn word_rect(&self, w: &Word) -> Rect {
        Rect {
            x: (i32::from(w.x) + self.x) as i16,
            y: (i32::from(w.y) + self.y) as i16,
            w: w.width,
            h: w.height,
        }
    }
    fn gap(&mut self, a: usize, b: usize, paint: u8) {
        let (Some(a), Some(b)) = (self.words.get(a), self.words.get(b)) else {
            return;
        };
        if a.row != b.row || a.pageOffset != b.pageOffset {
            return;
        }
        let left = (i32::from(a.x) + i32::from(a.width)).min(i32::from(b.x) + i32::from(b.width));
        let right = i32::from(a.x).max(i32::from(b.x));
        if left < right {
            self.geometry(
                Rect {
                    x: (left + self.x) as i16,
                    y: (i32::from(a.y) + self.y) as i16,
                    w: (right - left) as i16,
                    h: a.height,
                },
                paint,
                false,
            );
        }
    }
}
/// # Safety
/// Target storage is exclusively writable; words and strings are immutable and
/// disjoint from it.
pub unsafe fn paint(
    state: &State,
    words: &[Word],
    layout: &Layout,
    target: &GlyphTarget,
) -> Result<(), Error> {
    if !state.valid(words)
        || !target.valid()
        || target.buffer.is_null()
        || words.len() > u16::MAX as usize
    {
        return Err(Error::Invalid);
    }
    let (x, y) = state.offsets(words, layout);
    let mut painter = Painter {
        target,
        words,
        x,
        y,
    };
    let (first, last) = state.bounds();
    let mut previous = None;
    for (index, w) in words.iter().enumerate().take(last + 1).skip(first) {
        if i32::from(w.pageOffset) != state.page {
            continue;
        }
        if let Some(p) = previous {
            painter.gap(p, index, 2);
        }
        painter.geometry(painter.word_rect(w), 2, false);
        previous = Some(index);
    }
    if layout.touch == 0 || state.range_start < 0 {
        painter.geometry(painter.word_rect(&words[state.selected as usize]), 0, true);
    }
    Ok(())
}
