#![forbid(unsafe_code)]
//! The painted page keeps one run per wrapped line, including its internal
//! spaces. Selection has a separate word-level encoding.

extern crate alloc;
use super::definition_physical::SelectionLine;
use alloc::vec::Vec;
use xp_core::{
    page,
    section::{Kind, Record},
};
use xp_layout::page::builder::{self, Builder, Content, PackedLine};

pub(super) enum Error {
    Invalid,
    Buffer(usize),
    Line(usize),
}

// The 32-bit Page header and cached ElementData views are part of the
// original admission budget, even though replay only reads the arena.
fn allocation(arena: usize, count: usize) -> usize {
    crate::book_policy::xp_book_page_allocation(40, arena, 4, count, 36)
}

pub(super) fn encode(
    text: &[u8],
    lines: &[SelectionLine],
    per_page: i32,
    page: i32,
    height: impl FnOnce() -> i32,
) -> Result<Vec<u8>, Error> {
    let rows = usize::try_from(per_page).map_err(|_| Error::Invalid)?;
    let first = usize::try_from(page)
        .ok()
        .and_then(|p| p.checked_mul(rows))
        .ok_or(Error::Invalid)?;
    let remaining = lines.get(first..).ok_or(Error::Invalid)?;
    let lines = &remaining[..remaining.len().min(rows)];
    let mut count = 0;
    let mut total = 0usize;
    for line in lines.iter().filter(|l| l.len != 0) {
        count += 1;
        total = total
            .checked_add(line.span(text).ok_or(Error::Invalid)?.len() + 1)
            .ok_or(Error::Invalid)?;
    }
    let capacity = builder::line_capacity(count, count, total, false, false, 0);
    if capacity > 8192 || allocation(page::plain_line_arena_capacity(capacity, count), count) > 8192
    {
        return Err(Error::Invalid);
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|_| Error::Buffer(capacity))?;
    bytes.resize(capacity, 0);
    let mut builder = Builder::new(&mut bytes).map_err(|_| Error::Invalid)?;
    let height = height();
    for (row, line) in lines.iter().enumerate() {
        if line.len == 0 {
            continue;
        }
        let span = line.span(text).ok_or(Error::Invalid)?;
        let mut run = [0; 192];
        run[..span.len()].copy_from_slice(span);
        let end = line
            .start
            .checked_add(span.len() as u32)
            .ok_or(Error::Invalid)?;
        let packed = PackedLine {
            text: &run[..=span.len()],
            offsets: &[0],
            positions: &[0],
            sources: &[line.start, end],
            styles: &[u8::from(line.bold)],
            paragraph_start: u16::MAX,
            block: Record {
                kind: Kind::BlockStyle as u32,
                ..Record::default()
            },
            boundaries: &[],
            suffixes: &[],
            ruby: &&[][..],
            display: None,
            fonts: None,
        };
        let y = (row as i32).wrapping_mul(height) as i16;
        builder
            .append(0, y, Content::Line(&packed))
            .map_err(|_| Error::Line(capacity))?;
    }
    let size = builder.finish().map_err(|_| Error::Invalid)?.len();
    bytes.truncate(size);
    Ok(bytes)
}
