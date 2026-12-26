// SAFETY(unsafe_code): Retained end-page labels own bounded native arrays and borrow the Files comparator.
//! Re-read the three labels of a retained end page without allocating STL strings.
//! Tied names insert before an existing row. Strip extensions only after sorting.
use super::card::{Block, Card, Name};
use core::{ffi::CStr, slice};

const LIMIT: usize = 500;
unsafe extern "C" {
    safe fn xp_book_show_hidden() -> bool;
    safe fn xp_book_less(a: Name, b: Name) -> bool;
}

fn less(a: &CStr, b: &CStr) -> bool {
    xp_book_less(a.into(), b.into())
}

#[repr(transparent)]
pub(crate) struct Label(Block);
impl Label {
    fn allocate(n: usize) -> Option<Self> {
        Block::new(n).map(Self)
    }
    pub(crate) fn text(&self) -> &CStr {
        // SAFETY: Scratch is zeroed and every label copy includes the final NUL.
        unsafe { CStr::from_ptr(self.0.as_ptr().cast()) }
    }
    fn copy(name: &CStr) -> Option<Self> {
        let bytes = name.to_bytes_with_nul();
        let value = Self::allocate(bytes.len())?;
        // SAFETY: The fresh block has exactly bytes.len() bytes and cannot alias the source.
        unsafe {
            value
                .0
                .as_ptr()
                .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len())
        }
        Some(value)
    }
    fn strip_extension(&mut self) {
        if let Some(dot) = self.text().to_bytes().iter().rposition(|&b| b == b'.') {
            // SAFETY: The index belongs to this exclusively owned label.
            unsafe { self.0.as_ptr().add(dot).write(0) }
        }
    }
}
pub(crate) type Names = [Option<Label>; 3];

fn scan(folder: &CStr, current: &CStr, rows: &mut Names) -> Option<usize> {
    let card = Card::<2>::new();
    let dir = card.open(folder);
    if !dir.directory() {
        return None;
    }
    let buffer = Label::allocate(LIMIT)?;
    // SAFETY: The zeroed array is exclusively owned for this scan.
    let buf = unsafe { slice::from_raw_parts_mut(buffer.0.as_ptr(), LIMIT) };
    dir.rewind();
    let mut count = 0;
    loop {
        let entry = dir.next();
        if !entry.valid() {
            break;
        }
        if entry.directory() {
            continue;
        }
        if entry.name(buf) == 0 {
            return None;
        }
        let name = CStr::from_bytes_until_nul(buf).ok()?;
        let bytes = name.to_bytes();
        if (!xp_book_show_hidden() && bytes.first() == Some(&b'.'))
            || !super::builder::supported(bytes)
            || !less(current, name)
        {
            continue;
        }
        let mut at = 0;
        while at < count && less(rows.get(at)?.as_ref()?.text(), name) {
            at += 1;
        }
        if at == rows.len() {
            continue;
        }
        let next = Label::copy(name)?;
        let tail = rows.get_mut(at..)?;
        tail.rotate_right(1);
        *tail.first_mut()? = Some(next);
        count = rows.len().min(count + 1);
    }
    for name in rows.iter_mut().flatten() {
        name.strip_extension();
    }
    Some(count)
}

#[inline(never)]
pub(crate) fn read_labels(folder: &CStr, current: &CStr, out: &mut Names) -> i32 {
    scan(folder, current, out).map_or(-1, |n| n as i32)
}
