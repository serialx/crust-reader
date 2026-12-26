#![forbid(unsafe_code)]
//! Measured title lengths survive a selection move inside the published
//! commands. The clear command keeps the font generation they belong to.
use crate::app::row_presenter::chapter_cuts::Cuts as Lengths;
use xp_ui::{
    scene::{Command, Kind},
    xtc::TITLE,
};

/// The lengths of the visible titles. They hold no text.
pub(super) struct Cuts(Lengths);

fn title(c: &Command) -> bool {
    c.kind == Kind::TextHandle as u8 && c.max_lines == 1 && c.align == 0 && c.resource < TITLE
}

impl Cuts {
    pub(super) fn new() -> Self {
        Self(Lengths {
            stride: 1,
            ..Lengths::default()
        })
    }

    pub(super) fn lengths(&mut self) -> &mut Lengths {
        &mut self.0
    }

    fn slot(&self, c: &Command) -> Option<usize> {
        let slot = c.resource.wrapping_sub(self.0.first) as usize;
        (c.font == self.0.font
            && c.style == self.0.style
            && c.rect.w == self.0.width
            && slot < self.0.lengths.len())
        .then_some(slot)
    }

    /// Nonempty chapter names are immutable while the XTC owns the arena.
    #[inline(never)]
    pub(super) fn read(&mut self, commands: &[Command]) {
        let Some((clear, rows)) = commands.split_first() else {
            return;
        };
        self.0.generation = u32::from(clear.text_start) | (u32::from(clear.text_len) << 16);
        for c in rows {
            if c.text_len == 0 || !title(c) {
                continue;
            }
            if self.0.first == 0 {
                self.0.first = c.resource;
                self.0.font = c.font;
                self.0.width = c.rect.w;
                self.0.style = c.style;
            }
            if let Some(slot) = self.slot(c) {
                self.0.lengths[slot] = c.text_len;
            }
        }
    }

    /// The recorder may only reuse lengths of a list that starts at the same row.
    pub(super) fn begin_at(&mut self, commands: &[Command]) {
        let first = commands
            .iter()
            .skip(1)
            .find(|c| c.kind == Kind::TextHandle as u8 && c.resource < TITLE);
        if let Some(c) = first {
            if self.0.first != c.resource {
                self.0.first = c.resource;
                self.0.generation = 0;
            }
        }
    }

    /// Unnamed rows show a translated label, so their length is never kept.
    #[inline(never)]
    pub(super) fn save(&self, commands: &mut [Command], named: impl Fn(u32) -> bool) {
        if self.0.generation == 0 {
            return;
        }
        let Some((clear, rows)) = commands.split_first_mut() else {
            return;
        };
        clear.text_start = self.0.generation as u16;
        clear.text_len = (self.0.generation >> 16) as u16;
        for c in rows {
            if title(c) && named(c.resource) {
                if let Some(slot) = self.slot(c) {
                    c.text_len = self.0.lengths[slot];
                }
            }
        }
    }
}
