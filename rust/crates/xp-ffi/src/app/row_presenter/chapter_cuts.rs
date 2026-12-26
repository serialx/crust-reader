#![forbid(unsafe_code)]
//! The ellipsis cuts of one-line chapter titles. A list saves where each title was cut, so the
//! next selection move draws the same lines without measuring them again.
use xp_ui::{
    network::wifi_resources::{text, Error, SmallZ},
    scene::{Command, Kind},
};

const ELLIPSIS: &[u8] = "…".as_bytes();

/// Same layout as XpChapterCuts in xp_simple_screen.h. It holds no text.
///
/// The title of row `i` has the handle `first + i * stride`. All rows share one font, style and
/// width. `generation` is the font table generation of the lengths.
#[repr(C)]
#[derive(Default)]
pub(in crate::app) struct Cuts {
    pub generation: u32,
    pub first: u32,
    pub font: i32,
    pub width: i16,
    pub style: u8,
    pub stride: u8,
    /// Bytes of the title before the ellipsis. Zero means that the title must be measured.
    pub lengths: [u16; 24],
}
const _: () = assert!(size_of::<Cuts>() == 64 && align_of::<Cuts>() == 4);

impl Cuts {
    fn slot(&self, c: &Command) -> Option<usize> {
        if c.kind != Kind::TextHandle as u8
            || c.max_lines != 1
            || c.align != 0
            || c.style > 1
            || c.rect.w <= 0
        {
            return None;
        }
        let offset = c.resource.checked_sub(self.first)?;
        let stride = u32::from(self.stride);
        if offset.checked_rem(stride)? != 0 {
            return None;
        }
        Some((offset / stride) as usize).filter(|&slot| slot < self.lengths.len())
    }

    /// Write the line that fits the row of `c` to `line` and remember its cut.
    ///
    /// `Ok(false)` means that `c` is not a chapter title. Draw it in the ordinary way. An error is
    /// a refused allocation, and the caller must refuse the whole recording. `title` has no NUL.
    #[inline(never)]
    pub(in crate::app) fn fit(
        &mut self,
        c: &Command,
        title: &[u8],
        generation: u32,
        line: &mut SmallZ,
        mut measure: impl FnMut(&[u8]) -> i32,
    ) -> Result<bool, Error> {
        let Some(slot) = self.slot(c) else {
            return Ok(false);
        };
        if (self.generation, self.font, self.style, self.width)
            != (generation, c.font, c.style, c.rect.w)
        {
            self.lengths.fill(0);
            self.generation = generation;
            self.font = c.font;
            self.width = c.rect.w;
            self.style = c.style;
        }
        line.try_reserve(title.len() + ELLIPSIS.len())?;
        let cut = usize::from(self.lengths[slot]);
        if cut != 0 && cut < title.len() {
            line.write_joined(&[&title[..cut], ELLIPSIS])?;
            return Ok(true);
        }
        text::truncate(line, title, c.rect.w.into(), |z| measure(&z[..z.len() - 1]))?;
        // Zero also stands for a title that fits, so it is measured again.
        self.lengths[slot] = line
            .as_bytes()
            .strip_suffix(ELLIPSIS)
            .filter(|kept| line.as_bytes() != title && kept.len() < title.len())
            .filter(|kept| title.starts_with(kept))
            .and_then(|kept| u16::try_from(kept.len()).ok())
            .filter(|&kept| usize::from(kept) + ELLIPSIS.len() <= usize::from(u16::MAX))
            .unwrap_or(0);
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
