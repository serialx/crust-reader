//! One directory pass for both the reader's native list and its retained popup.
//! The live list keeps extensions and rejects ties at the full-list cutoff.
//! Replay inserts before a tied row and strips extensions only after sorting.
use super::card::{xp_card_free, xp_card_zeroed, Card};
use core::{
    ffi::{c_char, c_void, CStr},
    ptr::NonNull,
    slice,
};

const LIMIT: usize = 500;
type Native = *mut c_void;
unsafe extern "C" {
    safe fn xp_book_show_hidden() -> bool;
    fn xp_book_less(a: *const c_char, b: *const c_char) -> bool;
    fn xp_book_folder_error(path: *const c_char);
    safe fn xp_book_name_oom(n: i32);
    fn xp_book_names_reserve(names: Native, count: usize);
    fn xp_book_name_at(names: Native, i: usize) -> *const c_char;
    fn xp_book_name_insert(names: Native, at: usize, name: *const c_char);
    fn xp_book_name_pop(names: Native);
}

fn less(a: &CStr, b: &CStr) -> bool {
    // SAFETY: The same synchronous natural comparator is used by the Files browser.
    unsafe { xp_book_less(a.as_ptr(), b.as_ptr()) }
}

#[repr(transparent)]
pub(crate) struct Label(NonNull<u8>);
impl Label {
    fn allocate(n: usize) -> Option<Self> {
        NonNull::new(xp_card_zeroed(n)).map(Self)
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
impl Drop for Label {
    fn drop(&mut self) {
        // SAFETY: Label owns the array allocated by the paired native new[] leaf.
        unsafe { xp_card_free(self.0.as_ptr()) }
    }
}
pub(crate) type Names = [Option<Label>; 3];

enum Rows<'a> {
    Live(Native),
    Replay(&'a mut Names),
}
impl Rows<'_> {
    fn at(&self, i: usize) -> Option<&CStr> {
        match self {
            // SAFETY: The scan only visits indices below its inserted count, before mutation.
            Self::Live(v) => Some(unsafe { CStr::from_ptr(xp_book_name_at(*v, i)) }),
            Self::Replay(rows) => Some(rows.get(i)?.as_ref()?.text()),
        }
    }
    fn insert(&mut self, at: usize, name: &CStr, full: bool) -> Option<()> {
        match self {
            Self::Live(v) => {
                // SAFETY: at is at most the current length. The caller reserved one extra row.
                unsafe {
                    xp_book_name_insert(*v, at, name.as_ptr());
                    if full {
                        xp_book_name_pop(*v);
                    }
                }
            }
            Self::Replay(rows) => {
                let next = Label::copy(name)?;
                let tail = rows.get_mut(at..)?;
                tail.rotate_right(1);
                *tail.first_mut()? = Some(next);
            }
        }
        Some(())
    }
}

fn scan(folder: &CStr, current: &CStr, limit: usize, mut rows: Rows<'_>) -> Option<usize> {
    let card = Card::<2>::new();
    let dir = card.open(folder);
    let live = matches!(rows, Rows::Live(_));
    if !dir.directory() {
        if live {
            // SAFETY: The folder string is borrowed for the log call.
            unsafe { xp_book_folder_error(folder.as_ptr()) };
        }
        return None;
    }
    if live {
        dir.rewind();
    }
    let Some(buffer) = Label::allocate(LIMIT) else {
        if live {
            xp_book_name_oom(LIMIT as i32);
        }
        return None;
    };
    // SAFETY: The zeroed array is owned for the scan and no other handle reads it.
    let buf = unsafe { slice::from_raw_parts_mut(buffer.0.as_ptr(), LIMIT) };
    if let Rows::Live(v) = rows {
        let n = limit.checked_add(1)?;
        // SAFETY: The native reader lends a fresh vector for the whole scan.
        unsafe { xp_book_names_reserve(v, n) }
    } else {
        dir.rewind();
    }
    let mut count = 0;
    loop {
        let entry = dir.next();
        if !entry.valid() {
            break;
        }
        if entry.directory() {
            continue;
        }
        if entry.name(buf) == 0 && !live {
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
        if live && count == limit && !less(name, rows.at(count.checked_sub(1)?)?) {
            continue;
        }
        let mut at = 0;
        while at < count && less(rows.at(at)?, name) {
            at += 1;
        }
        if at == limit {
            continue;
        }
        rows.insert(at, name, count == limit)?;
        count = limit.min(count + 1);
    }
    if let Rows::Replay(names) = rows {
        for name in names.iter_mut().flatten() {
            name.strip_extension();
        }
    }
    Some(count)
}

#[inline(never)]
pub(crate) fn read_labels(folder: &CStr, current: &CStr, out: &mut Names) -> i32 {
    scan(folder, current, out.len(), Rows::Replay(out)).map_or(-1, |n| n as i32)
}

/// # Safety
/// The C++ reader lends two C strings and an empty vector through return.
#[no_mangle]
pub unsafe extern "C" fn xp_book_find(
    folder: *const c_char,
    current: *const c_char,
    limit: usize,
    out: Native,
) {
    // SAFETY: Both inputs are the native reader's live strings.
    let (folder, current) = unsafe { (CStr::from_ptr(folder), CStr::from_ptr(current)) };
    let _ = scan(folder, current, limit, Rows::Live(out));
}

/// # Safety
/// The host provides two terminated strings and three output slots.
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_book_labels(
    folder: *const c_char,
    current: *const c_char,
    out: &mut Names,
) -> i32 {
    // SAFETY: All slots start null and transfer their ownership to the test.
    unsafe { read_labels(CStr::from_ptr(folder), CStr::from_ptr(current), out) }
}
