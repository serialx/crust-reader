//! The twelve-entry scratch and on-command encoding of ListBandPresentation::RowCuts.
use xp_ui::scene::{Command, Kind, Rect};

#[derive(Clone, Copy, Default)]
struct Cut {
    handle: u32,
    width: i16,
    height: u8,
    first: u16,
    second: u16,
    hidden: bool,
}
#[derive(Default)]
pub struct Cuts {
    rows: [Cut; 12],
    count: usize,
    face: (i32, u8),
    hidden: Option<(Rect, Rect)>,
    generation: Option<u32>,
}

fn label(c: &Command) -> bool {
    c.kind == Kind::TextHandle as u8
        && c.max_lines == 2
        && c.align == 0
        && c.style <= 1
        && c.resource < 0x10000000
        && c.resource % 4 == 1
}

impl Cuts {
    pub fn read(generation: Option<u32>, commands: &[Command]) -> Self {
        let mut cuts = Self::default();
        cuts.reset(generation, commands);
        cuts
    }
    pub fn reset(&mut self, generation: Option<u32>, commands: &[Command]) {
        self.generation = generation;
        self.count = 0;
        self.hidden = None;
        let Some((clear, rest)) = commands.split_first() else {
            return;
        };
        if clear.kind != Kind::Clear as u8
            || Some(u32::from(clear.text_start) | (u32::from(clear.text_len) << 16)) != generation
        {
            return;
        }
        let mut clip = Rect::default();
        for c in rest {
            if c.kind == Kind::Clip as u8 {
                clip = c.rect
            }
            if c.kind == Kind::Pop as u8 {
                clip = Rect::default()
            }
            if !label(c) || c.text_start == 0 || c.width == 0 {
                continue;
            }
            let hidden = c.radius != 0 && clip.w != 0;
            if self.add(
                (c.font, c.style),
                Cut {
                    handle: c.resource,
                    width: c.rect.w,
                    height: c.width,
                    first: c.text_start,
                    second: c.text_len,
                    hidden,
                },
            ) && hidden
            {
                self.hidden = Some((c.rect, clip));
            }
        }
    }
    fn add(&mut self, face: (i32, u8), cut: Cut) -> bool {
        if self.generation.is_none()
            || self.count == self.rows.len()
            || (self.count != 0 && face != self.face)
        {
            return false;
        }
        self.face = face;
        self.rows[self.count] = cut;
        self.count += 1;
        true
    }
    pub fn has(&self, handle: u32) -> bool {
        self.rows[..self.count].iter().any(|r| r.handle == handle)
    }
    pub fn forget(&mut self, handle: u32) {
        for row in &mut self.rows[..self.count] {
            if row.handle == handle {
                row.handle = 0;
            }
        }
    }
    pub fn measure(
        &mut self,
        handle: u32,
        face: (i32, u8),
        width: i16,
        generation: Option<u32>,
        measure: impl FnOnce() -> Result<(i32, Option<(u16, u16)>), xp_ui::scene::Error>,
    ) -> Result<i32, xp_ui::scene::Error> {
        let valid = generation.is_some() && generation == self.generation;
        if let Some(c) = self.rows[..self.count]
            .iter_mut()
            .find(|c| c.handle == handle)
        {
            if valid && self.face == face && c.width == width {
                return Ok(c.height.into());
            }
            c.handle = 0;
        }
        let (height, split) = measure()?;
        if valid && (1..=255).contains(&height) {
            let (first, second) = split.unwrap_or_default();
            self.add(
                face,
                Cut {
                    handle,
                    width,
                    height: height as u8,
                    first,
                    second,
                    hidden: false,
                },
            );
        }
        Ok(height)
    }
    /// The renderer supplies the two actual wrapped slices. A non-prefix
    /// (e.g. substitution) takes the ordinary text path.
    pub fn split(text: &[u8], a: &[u8], b: &[u8]) -> Option<(u16, u16)> {
        if a.is_empty() || a.len() >= text.len() || a.len() >= 0x8000 {
            return None;
        }
        let rest = text.strip_prefix(a)?;
        let rest = rest.strip_prefix(b" ").unwrap_or(rest);
        let (tail, flag) = if b == rest {
            (b, 0)
        } else {
            (b.strip_suffix("…".as_bytes())?, 0x8000)
        };
        (tail.len() < 0x8000 && rest.starts_with(tail))
            .then_some((a.len() as u16, tail.len() as u16 | flag))
    }
    /// Resolve both runs before painting either. The sink reports whether
    /// the second line advanced the text cursor in this exact clip.
    #[cfg(test)]
    pub fn paint(
        &mut self,
        c: &Command,
        clip: Rect,
        generation: u32,
        text: &[u8],
        line: i16,
        mut draw: impl FnMut(Command, &[u8]) -> bool,
    ) -> bool {
        if !label(c)
            || self.generation != Some(generation)
            || self.face != (c.font, c.style)
            || line <= 0
        {
            return false;
        }
        let Some(cut) = self.rows[..self.count]
            .iter_mut()
            .find(|cut| cut.handle == c.resource && cut.width == c.rect.w)
        else {
            return false;
        };
        let first = usize::from(cut.first);
        let second = usize::from(cut.second & 0x7fff);
        if first == 0 || first >= 224 || first >= text.len() || second + 3 >= 224 {
            return false;
        }
        let start = first + usize::from(text[first] == b' ');
        let Some(tail) = text.get(start..start + second) else {
            return false;
        };
        let mut run = *c;
        run.max_lines = 0;
        let y = i32::from(run.rect.y) + (i32::from(c.rect.h) - 2 * i32::from(line)).max(0) / 2;
        let (Ok(top), Ok(bottom)) = (i16::try_from(y), i16::try_from(y + i32::from(line))) else {
            return false;
        };
        run.rect.y = top;
        draw(run, &text[..first]);
        if cut.hidden && self.hidden == Some((c.rect, clip)) {
            return true;
        }
        run.rect.y = bottom;
        let mut part = [0; 224];
        part[..second].copy_from_slice(tail);
        let n = if cut.second & 0x8000 != 0 {
            part[second..second + 3].copy_from_slice("…".as_bytes());
            second + 3
        } else {
            second
        };
        cut.hidden = !draw(run, &part[..n]);
        if cut.hidden {
            self.hidden = Some((c.rect, clip))
        }
        true
    }

    /// Hash the commands without the values that `save` adds. They depend on the current load of
    /// the font and on the rows measured before, so a kept list has others when it is rebuilt.
    #[inline(never)]
    pub fn signature(commands: &[Command]) -> u64 {
        commands.iter().fold(0, |hash, &(mut c)| {
            if c.kind == Kind::Clear as u8 {
                (c.text_start, c.text_len) = (0, 0);
            } else if label(&c) {
                (c.text_start, c.text_len, c.width, c.radius) = (0, 0, 0, 0);
            }
            super::extend(hash, &super::signature(&[c]).to_le_bytes())
        })
    }

    pub fn save(&self, commands: &mut [Command], generation: Option<u32>) {
        let Some(g) = self
            .generation
            .filter(|_| self.generation == generation && self.count > 0)
        else {
            return;
        };
        let Some((clear, rest)) = commands.split_first_mut() else {
            return;
        };
        if clear.kind != Kind::Clear as u8 {
            return;
        }
        clear.text_start = g as u16;
        clear.text_len = (g >> 16) as u16;
        let mut clip = Rect::default();
        for c in rest {
            if c.kind == Kind::Clip as u8 {
                clip = c.rect
            }
            if c.kind == Kind::Pop as u8 {
                clip = Rect::default()
            }
            if !label(c) || self.face != (c.font, c.style) {
                continue;
            }
            if let Some(cut) = self.rows[..self.count]
                .iter()
                .find(|r| r.handle == c.resource && r.width == c.rect.w && r.first != 0)
            {
                c.text_start = cut.first;
                c.text_len = cut.second;
                c.width = cut.height;
                c.radius = u8::from(cut.hidden && self.hidden == Some((c.rect, clip)));
            }
        }
    }
}
