use super::*;
use xp_ui::{home::rows::Row, scene::Error};

#[derive(Default)]
pub(super) struct Book {
    pub path: Text,
    pub title: Text,
    author: Text,
}
#[derive(Default)]
pub(super) struct Shelf {
    pub index: Index,
    pub query: Text,
    pub filtered: Vec<u16>,
    pub groups: Vec<u16>,
    pub pins: u8,
    ascending: [u16; recent::LIMIT],
    skips: [u16; recent::LIMIT],
    overlap: u8,
    failed: bool,
}
#[derive(Default)]
pub(super) struct Entry {
    book: Book,
    heading: Text,
    pub(super) icon: u8,
    width: i16,
    subtitle: bool,
}
impl Entry {
    pub fn row(&self, i: usize) -> Row {
        let h = i as u32 * 4 + 1;
        Row {
            label: h,
            subtitle: if self.subtitle { h + 1 } else { 0 },
            heading: if self.heading.is_empty() { 0 } else { h + 2 },
            icon: if self.icon != 0 { h + 3 } else { 0 },
            icon_size: self.width,
            ..Default::default()
        }
    }
    pub fn text(&self, h: u32) -> *const u8 {
        match h % 4 {
            1 => self.book.title.wire().data,
            2 => self.book.author.wire().data,
            3 => self.heading.wire().data,
            _ => &self.icon,
        }
    }
}
fn ptr_out(t: &mut Text) -> *mut c_void {
    ptr::from_mut(t).cast()
}
pub(super) fn translated(id: u16) -> &'static [u8] {
    unsafe { label(id).bytes().unwrap_or_default() }
}
impl Shelf {
    pub fn close(&mut self) {
        if !self.index.file.is_null() {
            unsafe { (physical().close)(self.index.file) };
            self.index.file = ptr::null_mut()
        }
    }
    pub fn count(&self) -> u16 {
        if self.index.file.is_null() {
            0
        } else {
            self.index.header.books
        }
    }
    pub fn facts(&self, s: &State) -> Facts {
        let books = s.books(
            self.count(),
            self.filtered.len() as u16,
            self.pins,
            self.overlap,
        );
        Facts {
            books,
            count: if s.collapsed != 0 {
                self.groups.len() as u16
            } else {
                books
            },
            filter_failed: self.failed.into(),
            ..Default::default()
        }
    }
    pub fn resolve(&mut self, s: &State) -> bool {
        let ok = xp_library_list_pins(&mut self.index, &mut self.ascending, &mut self.pins);
        if !ok {
            self.pins = 0
        }
        self.overlap(s);
        ok
    }
    pub fn overlap(&mut self, s: &State) {
        self.overlap = library::overlap(
            &self.ascending[..self.pins as usize],
            self.count(),
            s.sort & 1 != 0,
            &mut self.skips,
        ) as u8;
    }
    fn row(&self, s: &State, i: i32) -> u16 {
        s.row_for(
            i,
            self.pins,
            &self.filtered,
            &self.skips[..self.overlap as usize],
        ) as u16
    }
    fn pin(&self, s: &State, i: i32, b: &mut Book) -> Option<()> {
        let count = recent::count().min(self.pins as usize);
        if i as usize >= count {
            return None;
        }
        let index = if s.sort & 1 != 0 {
            i as usize
        } else {
            count - 1 - i as usize
        };
        let fields = recent::row_fields(index)?;
        for (field, value) in fields
            .iter()
            .zip([&mut b.path, &mut b.title, &mut b.author])
        {
            // SAFETY: The render lock excludes store edits until the three copies finish.
            value
                .assign(unsafe { slice::from_raw_parts(field.data, field.len) })
                .ok()?;
        }
        Some(())
    }
    fn initial(&mut self, s: &State, i: i32) -> u32 {
        let row = self.row(s, i);
        unsafe {
            xp_library_list_row(
                &mut self.index,
                s.sort,
                row,
                3,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        }
    }
    fn read(&mut self, s: &State, i: i32, book: &mut Book, name: bool, replay: bool) -> Option<()> {
        if i < i32::from(s.pinned(self.pins)) {
            return self.pin(s, i, book);
        }
        let row = self.row(s, i);
        book.title.clear();
        book.author.clear();
        let file = if name || replay {
            book.path.clear();
            ptr_out(&mut book.path)
        } else {
            ptr::null_mut()
        };
        let ok = unsafe {
            xp_library_list_row(
                &mut self.index,
                s.sort,
                row,
                replay as u8,
                ptr_out(&mut book.title),
                ptr_out(&mut book.author),
                file,
            )
        };
        if replay && ok == 0 {
            return None;
        }
        if replay {
            // Old replay buffers were NUL-terminated even for malformed CLX1 fields.
            for t in [&mut book.title, &mut book.author, &mut book.path] {
                if let Some(n) = t.bytes().iter().position(|&b| b == 0) {
                    t.resize_terminated(n)?;
                }
            }
        }
        if book.title.is_empty() {
            book.title
                .assign(if replay && !book.path.is_empty() {
                    book.path.bytes()
                } else {
                    translated(STR_LIBRARY_UNKNOWN_TITLE)
                })
                .ok()?;
        }
        Some(())
    }
    pub fn book(&mut self, s: &State, i: i32, title: bool) -> Option<Book> {
        let mut b = Book::default();
        if i < i32::from(s.pinned(self.pins)) {
            self.pin(s, i, &mut b)?;
        } else {
            let row = self.row(s, i);
            if unsafe {
                xp_library_list_row(
                    &mut self.index,
                    s.sort,
                    row,
                    2,
                    ptr_out(&mut b.path),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            } == 0
            {
                return None;
            }
            if title {
                self.read(s, i, &mut b, false, false)?;
            }
        }
        Some(b)
    }
    pub fn filter(&mut self, s: &mut State) {
        s.filter_started(!self.query.is_empty());
        self.groups.clear();
        self.failed = !self.matches(s, false);
    }
    pub fn matches(&mut self, s: &State, replay: bool) -> bool {
        self.filtered = Vec::new();
        let n = self.count() as usize;
        if self.query.is_empty() || n == 0 {
            return true;
        }
        let Ok(mut q) = Text::copy(self.query.bytes()) else {
            return false;
        };
        if self.filtered.try_reserve_exact(n).is_err() {
            return false;
        }
        let len = q.bytes().len();
        let Some(bytes) = q.resize_terminated(len) else {
            return false;
        };
        let mut author = Text::default();
        let count = unsafe {
            xp_library_list_filter(
                &mut self.index,
                s.sort,
                bytes,
                len,
                self.filtered.as_mut_ptr(),
                ptr_out(&mut author),
                replay,
            )
        };
        if count < 0 {
            return false;
        }
        // The reader wrote one initialized index per match, at most n.
        unsafe { self.filtered.set_len(count as usize) }
        true
    }
    pub fn groups(&mut self, s: &State, replay: bool) -> bool {
        let count = self.facts(s).books;
        self.groups.clear();
        if count == 0 || self.groups.try_reserve_exact(count as usize).is_err() {
            return false;
        }
        let mut prev = Text::default();
        let mut initial = 0;
        let mut b = Book::default();
        for i in 0..count {
            let starts = if s.sort >= 4 {
                if self.read(s, i.into(), &mut b, false, replay).is_none() {
                    return false;
                }
                let changed = prev.bytes() != b.author.bytes();
                mem::swap(&mut prev, &mut b.author);
                changed
            } else {
                let next = self.initial(s, i.into());
                mem::replace(&mut initial, next) != next
            };
            if i == 0 || starts {
                self.groups.push(i)
            }
        }
        !replay || !self.index.failed
    }
    #[inline(never)]
    pub fn window(
        &mut self,
        s: &State,
        first: u16,
        capacity: u16,
        window: &mut Vec<Entry>,
        cuts: &mut row_presenter::Cuts,
        replay: bool,
    ) -> Result<usize, Error> {
        let count = capacity.min(self.facts(s).count.saturating_sub(first)) as usize;
        if window.len() < count {
            window
                .try_reserve_exact(count - window.len())
                .map_err(|_| Error::Invalid)?;
            window.resize_with(count, Entry::default)
        }
        let by_author = s.sort >= 4;
        let folded = s.collapsed != 0;
        let mut last = 0;
        // Only the icon survives a display row. Reuse the file name buffer.
        let mut name = Text::default();
        let mut previous = Text::default();
        for i in 0..count {
            let position = first as usize + i;
            let index = if folded {
                *self.groups.get(position).ok_or(Error::Invalid)? as i32
            } else {
                position as i32
            };
            let (before, tail) = window.split_at_mut(i);
            let row = &mut tail[0];
            row.heading.clear();
            row.icon = 0;
            row.width = 0;
            row.subtitle = false;
            let handle = i as u32 * 4 + 1;
            let compare = cuts.has(handle);
            if compare {
                mem::swap(&mut previous, &mut row.book.title);
            }
            mem::swap(&mut name, &mut row.book.path);
            if !folded || by_author || replay {
                self.read(s, index, &mut row.book, !folded, replay)
                    .ok_or(Error::Invalid)?;
            }
            let initial = if !by_author && (s.sort >= 2 || folded) {
                self.initial(s, index)
            } else {
                0
            };
            let starts = if by_author {
                before
                    .last()
                    .is_none_or(|b| b.book.author.bytes() != row.book.author.bytes())
            } else {
                s.sort >= 2 && (i == 0 || last != initial)
            };
            last = initial;
            if folded || starts {
                let out = if folded {
                    &mut row.book.title
                } else {
                    &mut row.heading
                };
                heading(out, by_author, row.book.author.bytes(), initial).ok_or(Error::Invalid)?;
            }
            if !folded {
                row.subtitle = !by_author && !row.book.author.is_empty();
                if !row.book.path.is_empty() {
                    // A damaged index can carry a NUL before the end of the stored path.
                    let path = row.book.path.bytes();
                    let name = path.split(|&b| b == 0).next().unwrap_or_default();
                    row.icon = application::file_icon(name);
                    row.width = 32;
                }
            }
            mem::swap(&mut name, &mut row.book.path);
            // A row handle is relative to this window, not to the book.
            if compare && row.book.title.bytes() != previous.bytes() {
                cuts.forget(handle)
            }
        }
        if replay && self.index.failed {
            return Err(Error::Invalid);
        }
        Ok(count)
    }
}
fn heading(out: &mut Text, author: bool, raw: &[u8], initial: u32) -> Option<()> {
    if !author {
        let ch = char::from_u32(initial)
            .filter(|c| *c != '\0')
            .unwrap_or('#')
            .to_ascii_uppercase();
        return out.assign(ch.encode_utf8(&mut [0; 4]).as_bytes()).ok();
    }
    if raw.is_empty() {
        return out.assign(translated(STR_LIBRARY_UNKNOWN_AUTHOR)).ok();
    }
    if let Some(i) = raw
        .iter()
        .rposition(|&b| b == b' ')
        .filter(|&i| i + 1 < raw.len())
    {
        return out.assign_parts(&[&raw[i + 1..], b", ", &raw[..i]]).ok();
    }
    out.assign(raw).ok()
}
