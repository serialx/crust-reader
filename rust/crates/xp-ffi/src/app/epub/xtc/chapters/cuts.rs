//! Measured title lengths survive a selection move inside the published
//! commands. The clear command keeps the font generation they belong to.
use xp_ui::{
    scene::{Command, Kind},
    xtc::TITLE,
};

/// Same layout as XpChapterCuts in xp_simple_screen.h. It holds no text.
#[repr(C)]
#[derive(Default)]
pub(super) struct Cuts {
    generation: u32,
    first: u32,
    font: i32,
    width: i16,
    style: u8,
    stride: u8,
    lengths: [u16; 24],
}
const _: () = assert!(size_of::<Cuts>() == 64 && align_of::<Cuts>() == 4);

fn title(c: &Command) -> bool {
    c.kind == Kind::TextHandle as u8 && c.max_lines == 1 && c.align == 0 && c.resource < TITLE
}

impl Cuts {
    pub(super) fn new() -> Self {
        Self {
            stride: 1,
            ..Self::default()
        }
    }

    fn slot(&self, c: &Command) -> Option<usize> {
        let slot = c.resource.wrapping_sub(self.first) as usize;
        (c.font == self.font
            && c.style == self.style
            && c.rect.w == self.width
            && slot < self.lengths.len())
        .then_some(slot)
    }

    /// Nonempty chapter names are immutable while the XTC owns the arena.
    #[inline(never)]
    pub(super) fn read(&mut self, commands: &[Command]) {
        let Some((clear, rows)) = commands.split_first() else {
            return;
        };
        self.generation = u32::from(clear.text_start) | (u32::from(clear.text_len) << 16);
        for c in rows {
            if c.text_len == 0 || !title(c) {
                continue;
            }
            if self.first == 0 {
                self.first = c.resource;
                self.font = c.font;
                self.width = c.rect.w;
                self.style = c.style;
            }
            if let Some(slot) = self.slot(c) {
                self.lengths[slot] = c.text_len;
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
            if self.first != c.resource {
                self.first = c.resource;
                self.generation = 0;
            }
        }
    }

    /// Unnamed rows show a translated label, so their length is never kept.
    #[inline(never)]
    pub(super) fn save(&self, commands: &mut [Command], named: impl Fn(u32) -> bool) {
        if self.generation == 0 {
            return;
        }
        let Some((clear, rows)) = commands.split_first_mut() else {
            return;
        };
        clear.text_start = self.generation as u16;
        clear.text_len = (self.generation >> 16) as u16;
        for c in rows {
            if title(c) && named(c.resource) {
                if let Some(slot) = self.slot(c) {
                    c.text_len = self.lengths[slot];
                }
            }
        }
    }
}
