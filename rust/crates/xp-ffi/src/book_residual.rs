//! Residual facade policy. All spans and callbacks borrow synchronously.
use core::{
    ffi::{c_char, c_void},
    slice,
};
use xp_core::book::residual::{self as policy, Span};
use xp_core::book::residual_abi::*;
#[no_mangle]
pub unsafe extern "C" fn xp_book_bidi_should_shape(data: *const u8) -> u8 {
    policy::should_shape(data) as u8
}

#[no_mangle]
pub extern "C" fn xp_book_bidi_word_count(count: usize) -> u8 {
    policy::word_count(count) as u8
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_bidi_word_spans(
    data: *const u8,
    len: usize,
    offsets: *const u16,
    count: usize,
    output: usize,
) -> u8 {
    let offsets = if count == 0 {
        &[]
    } else {
        slice::from_raw_parts(offsets, count)
    };
    policy::word_spans(Span { data, len }.bytes(), offsets, output) as u8
}
#[no_mangle]
pub extern "C" fn xp_book_xtc_progress(loaded: u8, page: u32, pages: u32) -> u8 {
    policy::xtc_progress(loaded != 0, page, pages)
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_xtc_title(path: Span, metadata: Span) -> Span {
    if metadata.len == 0 {
        Span::new(policy::xtc_title(path.bytes()))
    } else {
        metadata
    }
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_image_kind(path: Span) -> u32 {
    policy::txt_kind(path.bytes())
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_cache_tag(path: Span) -> *const c_char {
    if policy::extension(path.bytes(), b".md") {
        c"<!-- MD_CACHE_VERSION: 2 -->".as_ptr()
    } else {
        c"<!-- TXT_CACHE_VERSION: 2 -->".as_ptr()
    }
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_discover_css(
    base: Span,
    path: Span,
    count: usize,
    ctx: *mut c_void,
    get: policy::GetPath,
) -> u8 {
    policy::discover_css(base.bytes(), path.bytes(), count, ctx, get) as u8
}

#[cfg(not(crust_shipping))]
mod legacy_document {
    use super::*;
    use xp_core::book::document;
    #[repr(C)]
    pub struct Services {
        pub ctx: *mut c_void,
        pub call: unsafe extern "C" fn(*mut c_void, u32, usize) -> usize,
        pub value: unsafe extern "C" fn(*mut c_void, u32) -> Span,
        pub assign: unsafe extern "C" fn(*mut c_void, u32, Span),
        pub diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32)>,
    }

    // Constructed only at the synchronous C entry below.
    struct Legacy<'a>(&'a Services);

    impl Legacy<'_> {
        fn value(&mut self, field: u32) -> Span {
            // SAFETY: The parser or guide remains live during this query.
            unsafe { (self.0.value)(self.0.ctx, field) }
        }
    }
    impl document::Services for Legacy<'_> {
        fn call(&mut self, op: u32, arg: usize) -> usize {
            // SAFETY: The caller lends this context through the document pass.
            unsafe { (self.0.call)(self.0.ctx, op, arg) }
        }
        fn log(&mut self, event: u32) {
            if let Some(log) = self.0.diagnostic {
                // SAFETY: The optional sink borrows the same live context.
                unsafe { log(self.0.ctx, event) };
            }
        }
        fn present(&mut self, field: u32) -> bool {
            self.value(field).len != 0
        }
        fn assign(&mut self, field: u32, selection: document::Assignment) -> bool {
            let value = self.value(field);
            // SAFETY: No operation can replace the borrowed bytes before assignment.
            let Some(bytes) = selection.select(unsafe { value.bytes() }) else {
                return false;
            };
            let selected = if bytes.is_empty() {
                value
            } else {
                Span::new(bytes)
            };
            // SAFETY: The receiver copies immediately and never keeps the span.
            unsafe { (self.0.assign)(self.0.ctx, field, selected) };
            true
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_book_document(s: *const Services, kind: u32, metadata: u8) -> u8 {
        let Some(s) = s.as_ref() else { return 0 };
        let s = &mut Legacy(s);
        (match kind {
            XP_BOOK_DOCUMENT_CONTAINER => document::container(s),
            XP_BOOK_DOCUMENT_NCX => document::toc(s, false),
            XP_BOOK_DOCUMENT_NAV => document::toc(s, true),
            XP_BOOK_DOCUMENT_OPF => document::opf(s, metadata != 0),
            _ => false,
        }) as u8
    }
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_css_parse_files(
    s: *const xp_core::book::css::ParseServices,
    count: usize,
    partial: u8,
) -> u32 {
    let Some(s) = s.as_ref() else {
        return XP_BOOK_CSS_PARSE_ERROR;
    };
    xp_core::book::css::parse_files(s, count, partial != 0)
}

use xp_core::book_io::zip_index;
#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_index(
    s: *const zip_index::Services,
    operation: u32,
    target: Span,
    last: Span,
    output: *mut xp_core::zip::Entry,
) -> u8 {
    let Some(s) = s.as_ref() else { return 0 };
    (match operation {
        XP_BOOK_ZIP_LOOKUP => {
            let Some(entry) = zip_index::lookup(s, target, last) else {
                return 0;
            };
            output.write(entry);
            true
        }
        XP_BOOK_ZIP_PATHS => zip_index::enumerate(s, true),
        XP_BOOK_ZIP_ENTRIES => zip_index::enumerate(s, false),
        _ => false,
    }) as u8
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_batch(
    s: *const zip_index::Services,
    count: usize,
    ctx: *mut c_void,
    get: unsafe extern "C" fn(*mut c_void, usize) -> zip_index::Target,
    set: unsafe extern "C" fn(*mut c_void, u16, u32) -> bool,
) -> usize {
    let Some(s) = s.as_ref() else { return 0 };
    zip_index::batch(s, count, ctx, get, set)
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_details(
    s: *const zip_index::DetailServices,
    cached: bool,
) -> bool {
    let Some(s) = s.as_ref() else { return false };
    zip_index::details(s, cached)
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_close(cursor: *mut u32, valid: *mut bool, last: *mut bool) {
    cursor.write(0);
    valid.write(false);
    last.write(false);
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_find_spine(
    target: Span,
    count: usize,
    filename: bool,
    ctx: *mut c_void,
    get: policy::GetPath,
) -> i32 {
    policy::find_spine(target.bytes(), count, filename, ctx, get)
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_directories(
    path: Span,
    ctx: *mut c_void,
    control: unsafe extern "C" fn(*mut c_void, u32, Span) -> bool,
) {
    policy::directories(path.bytes(), ctx, control)
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_title(path: Span) -> Span {
    Span::new(policy::txt_title(path.bytes()))
}
#[no_mangle]
pub extern "C" fn xp_book_path(kind: u32) -> *const c_char {
    match kind {
        XP_BOOK_PATH_HTML_DIRECTORY => c"/html",
        XP_BOOK_PATH_SECTIONS_DIRECTORY => c"/sections",
        XP_BOOK_PATH_HTML_DOCUMENT => c"/html/0.html",
        XP_BOOK_PATH_TEXT_HREF => c"content.html",
        XP_BOOK_PATH_COVER => c"/cover.bmp",
        XP_BOOK_PATH_THUMB_PATTERN => c"/thumb_[HEIGHT].bmp",
        XP_BOOK_PATH_THUMB_PREFIX => c"/thumb_",
        _ => c"",
    }
    .as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn xp_book_txt_metadata(
    ctx: *mut c_void,
    operation: unsafe extern "C" fn(*mut c_void, u32, Span) -> Span,
) {
    policy::txt_metadata(ctx, operation)
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub extern "C" fn xp_book_lookup(
    loaded: bool,
    index: i32,
    count: i32,
    toc: bool,
) -> policy::Lookup {
    policy::lookup(loaded, index, count, toc)
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_reclaim_content(
    before: usize,
    clear: unsafe extern "C" fn(),
    diagnostic: Option<unsafe extern "C" fn(usize)>,
) {
    policy::reclaim_content(before, clear, diagnostic)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub extern "C" fn xp_book_toc_spine(index: i32) -> policy::Lookup {
    policy::toc_spine(index)
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_href_path(path: Span) -> Span {
    let bytes = path.bytes();
    Span::new(&bytes[..bytes.iter().position(|&b| b == b'#').unwrap_or(bytes.len())])
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_zip_populate(s: *const zip_index::Services) -> bool {
    let Some(s) = s.as_ref() else { return false };
    zip_index::populate(s)
}
