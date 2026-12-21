//! Host preparation for list and reader dialogs. No native widget layout crosses this boundary.
const LIMIT: usize = 16;

pub struct Live<'a> {
    pub header: [Option<&'a str>; 3],
    pub labels: &'a [String],
    pub first: usize,
    pub current: usize,
    pub follow: bool,
    pub scroll: isize,
}

pub struct Saved {
    first: usize,
    count: usize,
    offsets: Vec<usize>,
    bytes: Vec<u8>,
}

impl Saved {
    pub fn capture(src: &Live, mut permit: impl FnMut(usize) -> bool) -> Option<Self> {
        let count = src.labels.len();
        let first = src.first;
        let rows = count.checked_sub(first)?.min(LIMIT);
        let mut offsets = Vec::new();
        if !permit((LIMIT + 3) * size_of::<usize>()) {
            return None;
        }
        offsets.try_reserve_exact(LIMIT + 3).ok()?;
        let labels = src.labels[first..first + rows]
            .iter()
            .map(|s| Some(s.as_str()));
        let fields = src.header.into_iter().chain(labels);
        let mut size = 0usize;
        for field in fields.clone() {
            if let Some(text) = field {
                offsets.push(size);
                size = size.checked_add(text.len() + 1)?;
            } else {
                offsets.push(usize::MAX);
            }
        }
        let mut bytes = Vec::new();
        if !permit(size) {
            return None;
        }
        bytes.try_reserve_exact(size).ok()?;
        for text in fields.flatten() {
            bytes.extend_from_slice(text.as_bytes());
            bytes.push(0);
        }
        Some(Self {
            first,
            count,
            offsets,
            bytes,
        })
    }

    fn text(&self, index: usize) -> Option<&str> {
        let rest = self.bytes.get(*self.offsets.get(index)?..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&rest[..end]).ok()
    }
}

// Only a trailing live option on the same widget is replaced. A message
// or a different widget consumes a separate slot.
pub fn option_slot<T>(used: usize, last: Option<&T>, widget: &T) -> Option<usize> {
    let replace = last.is_some_and(|p| std::ptr::eq(p, widget));
    let slot = used.checked_sub(usize::from(replace))?;
    (slot < 2).then_some(slot)
}

pub enum Dialog<'a, 'b> {
    Live(&'a mut Live<'b>),
    Saved(&'a Saved),
}

#[derive(Clone, Copy)]
pub struct Rect(pub i32, pub i32, pub i32, pub i32);

pub struct Metrics {
    pub safe: Rect,
    pub margin: i32,
    pub pad: i32,
    pub gap: i32,
    pub line: i32,
    pub selection_pad: i32,
    pub radius: i32,
    pub border: i32,
    pub pill: i32,
}

#[derive(Clone, Copy)]
pub enum Ink {
    White,
    Gray,
    Black,
}

pub enum Op<'a> {
    Fill(Ink, i32),
    Stroke(i32, i32),
    Text(&'a str, Ink, bool, u8),
}

pub trait Target {
    fn hints(&mut self);
    fn draw(&mut self, rect: Rect, op: Op);
    // The font service measures and supplies wrapped, positioned lines.
    fn lines(&mut self, rect: Rect, text: &str, bold: bool, limit: u8, paint: bool) -> i32;
}

impl Dialog<'_, '_> {
    pub fn record(
        mut self,
        selection: usize,
        hints: bool,
        m: &Metrics,
        out: &mut impl Target,
    ) -> bool {
        use Ink::*;
        use Op::*;
        if hints {
            out.hints();
        }
        let (count, header) = match &self {
            Self::Live(src) => (src.labels.len(), src.header),
            Self::Saved(src) => (src.count, std::array::from_fn(|i| src.text(i))),
        };
        if count == 0 {
            return false;
        }
        let Rect(x, y, w, h) = m.safe;
        let width = (w * 3 / 4).min(w - 2 * m.margin);
        let inner = width - 2 * m.pad;
        let step = m.line + 2 * m.selection_pad + m.gap;
        let mut base = 2 * m.pad;
        let mut body = 0;
        for (i, field) in header.iter().enumerate() {
            if let Some(s) = field {
                let height = out.lines(Rect(0, 0, inner, m.line), s, i == 0, [2, 3, 6][i], false);
                if i == 2 {
                    body = height;
                }
                base += height + if i < 2 { m.gap } else { 0 };
            }
        }
        let visible = ((h - 2 * m.margin - base) / step).clamp(1, count.min(LIMIT) as i32);
        let height = base + visible * step;
        let left = x + (w - width) / 2;
        let top = y + (h - height) / 2;
        let first = match self {
            Self::Live(ref mut src) if selection == src.current => {
                let n = visible as usize;
                if std::mem::take(&mut src.follow) && selection < count {
                    src.first = src
                        .first
                        .clamp((selection + 1).saturating_sub(n), selection);
                }
                src.first = src
                    .first
                    .saturating_add_signed(std::mem::take(&mut src.scroll))
                    .min(count - n);
                src.first
            }
            Self::Live(ref src) => src.first,
            Self::Saved(src) => src.first,
        };
        if first > count - visible as usize {
            return false;
        }
        let card = Rect(left, top, width, height);
        out.draw(card, Fill(White, m.radius));
        if m.border > 0 {
            out.draw(card, Stroke(m.radius, m.border));
        }
        let x = left + m.pad;
        let mut y = top + m.pad;
        for (i, field) in header[..2].iter().enumerate() {
            if let Some(s) = field {
                y += out.lines(Rect(x, y, inner, m.line), s, i == 0, 2 + i as u8, true) + m.gap;
            }
        }
        if let Some(s) = header[2] {
            out.draw(Rect(x, y, inner, body), Text(s, Black, false, 6));
        }
        y += body + m.gap;
        for i in 0..visible {
            let index = first + i as usize;
            let label = match &self {
                Self::Live(src) => src.labels[index].as_str(),
                Self::Saved(src) => src.text(3 + i as usize).unwrap(),
            };
            let (bg, fg) = if index != selection {
                (White, Black)
            } else if m.pill > 0 {
                (Black, White)
            } else {
                (Gray, Black)
            };
            let row = y + i * step;
            out.draw(Rect(x, row, inner, step - m.gap), Fill(bg, m.pill));
            out.draw(
                Rect(x + 4, row + 2, inner - 8, step - m.gap - 4),
                Text(label, fg, false, 1),
            );
        }
        if visible < count as i32 {
            let x = left + width - m.pad / 2 - 2;
            let track = visible * step - m.gap;
            let thumb = (track * visible / count as i32).max(4);
            let offset = (track - thumb) * first as i32 / (count as i32 - visible);
            out.draw(Rect(x, y, 4, track), Fill(Gray, 0));
            out.draw(Rect(x, y + offset, 4, thumb), Fill(Black, 0));
        }
        true
    }
}
