//! Book facade decisions over borrowed storage and platform operations.
use super::residual_abi::*;
use core::ffi::c_void;

/// # Safety
/// Text is a readable NUL-terminated string, unchanged for this call.
pub unsafe fn should_shape(mut text: *const u8) -> bool {
    let mut rtl = false;
    while *text != 0 {
        rtl |= crate::textm::native::bidi_workspace_byte(*text);
        text = text.add(1);
    }
    rtl
}
pub fn word_count(count: usize) -> bool {
    (2..=128).contains(&count)
}
pub fn word_spans(text: &[u8], offsets: &[u16], output: usize) -> bool {
    output == offsets.len()
        && offsets
            .iter()
            .all(|&o| text.get(o as usize..).is_some_and(|s| s.contains(&0)))
        && word_count(offsets.len())
}

/// The caller zero-pads a four- or six-byte progress record and validates the
/// cumulative sizes against book.bin before using them.
pub fn saved_percent(data: &[u8; 10], [before, through, size, _]: [u32; 4]) -> i32 {
    let page = u16::from_le_bytes([data[2], data[3]]);
    let total = u16::from_le_bytes([data[4], data[5]]);
    let fraction = if total > 0 && page != u16::MAX {
        f32::from(page.min(total)) / f32::from(total)
    } else {
        0.0
    };
    let progress = super::progress(size as usize, before as usize, through as usize, fraction);
    ((progress * 100.0 + 0.5) as i32).clamp(0, 100)
}

#[test]
fn saved_page_uses_chapter_weight_and_rounds_to_nearest_percent() {
    let percent = |page: u16, total: u16| {
        let mut record = [0; 10];
        record[2..4].copy_from_slice(&page.to_le_bytes());
        record[4..6].copy_from_slice(&total.to_le_bytes());
        saved_percent(&record, [10, 60, 100, 10])
    };
    assert_eq!(percent(3, 0), 10);
    assert_eq!(percent(1, 4), 23);
    assert_eq!(percent(u16::MAX, 4), 10);
    assert_eq!(percent(5, 4), 60);
    assert_eq!(saved_percent(&[0; 10], [100, 100, 100, 10]), 100);
}

pub fn xtc_progress(loaded: bool, page: u32, pages: u32) -> u8 {
    if !loaded || pages == 0 {
        0
    } else {
        page.wrapping_add(1).wrapping_mul(100).wrapping_div(pages) as u8
    }
}
pub fn basename(path: &[u8]) -> &[u8] {
    &path[path.iter().rposition(|&b| b == b'/').map_or(0, |p| p + 1)..]
}
pub fn xtc_title(path: &[u8]) -> &[u8] {
    let start = path.iter().rposition(|&b| b == b'/').map_or(0, |p| p + 1);
    let end = path
        .iter()
        .rposition(|&b| b == b'.')
        .filter(|&p| p > start)
        .unwrap_or(path.len());
    &path[start..end]
}
pub fn extension(path: &[u8], suffix: &[u8]) -> bool {
    path.get(path.len().saturating_sub(suffix.len())..)
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
}
pub fn txt_kind(path: &[u8]) -> u32 {
    if extension(path, b".bmp") {
        1
    } else if extension(path, b".jpg") || extension(path, b".jpeg") {
        2
    } else if extension(path, b".png") {
        3
    } else {
        0
    }
}
pub fn guide_image(html: &[u8]) -> &[u8] {
    for pattern in [b"xlink:href=\"".as_slice(), b"src=\""] {
        let mut cursor = 0;
        while let Some(pos) = html
            .get(cursor..)
            .and_then(|s| s.windows(pattern.len()).position(|w| w == pattern))
        {
            cursor += pos + pattern.len();
            if let Some(end) = html[cursor..].iter().position(|&b| b == b'"') {
                let reference = &html[cursor..cursor + end];
                if super::css::raster_kind(reference) != 0 {
                    return reference;
                }
            }
        }
    }
    &[]
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    pub data: *const u8,
    pub len: usize,
}
impl Span {
    pub fn new(data: &[u8]) -> Self {
        Self {
            data: data.as_ptr(),
            len: data.len(),
        }
    }
    /// # Safety
    /// The borrowed span is readable and remains valid for the returned lifetime.
    pub unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(self.data, self.len)
        }
    }
}

pub type GetPath = unsafe extern "C" fn(*mut c_void, usize) -> Span;
/// # Safety
/// GetPath returns a span valid until the next callback, and cannot modify base/path.
pub unsafe fn discover_css(
    base: &[u8],
    path: &[u8],
    count: usize,
    ctx: *mut c_void,
    get: GetPath,
) -> bool {
    if !path.starts_with(base) || !extension(path, b".css") {
        return false;
    }
    !(0..count).any(|i| get(ctx, i).bytes() == path)
}

/// # Safety
/// GetPath returns a borrowed path valid until the next call. No pointer is retained.
pub unsafe fn find_spine(
    target: &[u8],
    count: usize,
    filename: bool,
    ctx: *mut c_void,
    get: GetPath,
) -> i32 {
    find_spine_with(target, count, filename, |index, visit| {
        visit(get(ctx, index).bytes());
    })
}

/// Visit each path once, borrowing it only until the visitor returns.
/// An exact match ends the search even if an earlier filename matched.
pub fn find_spine_with(
    target: &[u8],
    count: usize,
    filename: bool,
    mut row: impl FnMut(usize, &mut dyn FnMut(&[u8])),
) -> i32 {
    if target.is_empty() {
        return if filename { -1 } else { -2 };
    }
    let name = basename(target);
    let mut fallback = -1;
    for index in 0..count {
        let mut exact = false;
        row(index, &mut |path| {
            exact = path == target;
            if !exact && filename && fallback == -1 && basename(path) == name {
                fallback = index as i32;
            }
        });
        if exact {
            return index as i32;
        }
    }
    fallback
}

#[test]
fn exact_spine_path_precedes_the_first_basename_match() {
    let paths = [b"a/ch.xhtml", b"b/ch.xhtml"];
    let find = |target: &[u8], filename| {
        find_spine_with(target, paths.len(), filename, |index, visit| {
            visit(paths[index]);
        })
    };
    assert_eq!(find(b"b/ch.xhtml", true), 1);
    assert_eq!(find(b"c/ch.xhtml", true), 0);
    assert_eq!(find(b"c/ch.xhtml", false), -1);
    // A failed or costly lookup past the first exact match must never run.
    let mut visits = 0;
    let mut visit = |index: usize, accept: &mut dyn FnMut(&[u8])| {
        visits += 1;
        accept(paths[index]);
    };
    assert_eq!(find_spine_with(b"", 2, false, &mut visit), -2);
    assert_eq!(find_spine_with(paths[0], 2, true, &mut visit), 0);
    assert_eq!(visits, 1);
}

/// # Safety
/// Control borrows path prefixes only for each call. Failed mkdir results are ignored.
pub unsafe fn directories(
    path: &[u8],
    ctx: *mut c_void,
    control: unsafe extern "C" fn(*mut c_void, u32, Span) -> bool,
) {
    if control(ctx, XP_BOOK_DIRECTORY_EXISTS, Span::new(path)) {
        return;
    }
    for (i, &byte) in path.iter().enumerate().skip(1) {
        if byte == b'/' {
            control(ctx, XP_BOOK_DIRECTORY_CREATE, Span::new(&path[..i]));
        }
    }
    control(ctx, XP_BOOK_DIRECTORY_CREATE, Span::new(path));
}
pub fn txt_title(path: &[u8]) -> &[u8] {
    let start = path
        .iter()
        .rposition(|&b| b == b'/' || b == b'\\')
        .map_or(0, |i| i + 1);
    let name = &path[start..];
    let end = name
        .iter()
        .rposition(|&b| b == b'.')
        .filter(|&i| i > 0)
        .unwrap_or(name.len());
    &name[..end]
}
/// # Safety
/// The callback returns a cover span that remains readable through the next call.
pub unsafe fn txt_metadata(
    ctx: *mut c_void,
    operation: unsafe extern "C" fn(*mut c_void, u32, Span) -> Span,
) {
    operation(ctx, XP_BOOK_TXT_META_TITLE, Span::new(&[]));
    operation(ctx, XP_BOOK_TXT_META_LANGUAGE, Span::new(b"en"));
    let cover = operation(ctx, XP_BOOK_TXT_META_FIND_COVER, Span::new(&[]));
    if cover.len != 0 {
        operation(ctx, XP_BOOK_TXT_META_COVER, cover);
    }
}

#[repr(C)]
pub struct Lookup {
    pub index: i32,
    pub diagnostic: u32,
}
pub fn lookup(loaded: bool, index: i32, count: i32, toc: bool) -> Lookup {
    if !loaded {
        Lookup {
            index: -1,
            diagnostic: XP_BOOK_LOOKUP_UNLOADED,
        }
    } else if index < 0 || index >= count {
        Lookup {
            index: if toc { -1 } else { 0 },
            diagnostic: XP_BOOK_LOOKUP_RANGE,
        }
    } else {
        Lookup {
            index,
            diagnostic: XP_BOOK_LOOKUP_NONE,
        }
    }
}

/// # Safety
/// Callbacks synchronously reclaim platform caches and report memory statistics.
pub unsafe fn reclaim_content(
    before: usize,
    clear: unsafe extern "C" fn(),
    diagnostic: Option<unsafe extern "C" fn(usize)>,
) {
    if before < 64 * 1024 {
        clear();
        if let Some(log) = diagnostic {
            log(before);
        }
    }
}
pub fn toc_spine(index: i32) -> Lookup {
    Lookup {
        index: if index < 0 { 0 } else { index },
        diagnostic: if index < 0 {
            XP_BOOK_LOOKUP_MISSING
        } else {
            XP_BOOK_LOOKUP_NONE
        },
    }
}
