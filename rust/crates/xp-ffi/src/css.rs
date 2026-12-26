//! The reader owns the rules. Host oracles also use a streaming C handle.
extern crate alloc;
use alloc::{alloc::alloc, boxed::Box, vec::Vec};
use core::alloc::Layout;
#[cfg(not(target_os = "none"))]
use core::ptr;
use xp_core::css::{
    self, Diagnostic, Diagnostics, Error, Store, Stream, CACHE_BUFFER_BYTES, CACHE_VERSION,
    MAX_CACHE_KEY_BYTES, WIRE_BYTES,
};

pub struct Css {
    pub(crate) store: Store,
    stream: Option<Box<Stream>>,
    cache: Option<Box<CacheReader>>,
    write_offset: usize,
    write_header: bool,
    complete: bool,
    feed_failed: bool,
}
#[repr(C)]
#[derive(Default)]
pub struct CacheDiagnostic {
    pub(crate) event: u32,
    pub(crate) a: u32,
    pub(crate) b: u32,
}
/// Takes the cache file in pieces of any size; each record is collected before it is added.
pub(crate) struct CacheReader {
    bytes: Vec<u8>,
    header: Option<Header>,
}

struct Header {
    partial: bool,
    expected: usize,
    read: usize,
}

pub(crate) fn boxed<T>(value: T) -> Option<Box<T>> {
    if core::mem::size_of::<T>() == 0 {
        return Some(Box::new(value));
    }
    // SAFETY: nonzero layout and the same allocator as Box.
    let p = unsafe { alloc(Layout::new::<T>()).cast::<T>() };
    if p.is_null() {
        return None;
    }
    // SAFETY: the fresh allocation holds one T and ownership moves into Box.
    unsafe {
        p.write(value);
        Some(Box::from_raw(p))
    }
}
fn error(e: Error) -> i32 {
    match e {
        Error::Limit | Error::Invalid => 2,
        Error::OutOfMemory => 1,
    }
}
unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, n)
    }
}
#[repr(C)]
pub struct Slice {
    data: *const u8,
    len: usize,
}
impl Slice {
    unsafe fn bytes(&self) -> &[u8] {
        bytes(self.data, self.len)
    }
}

#[cfg(not(target_os = "none"))]
#[no_mangle]
pub extern "C" fn xp_css_create() -> *mut Css {
    Css::new().map_or(ptr::null_mut(), Box::into_raw)
}
impl Css {
    pub(crate) fn new() -> Option<Box<Self>> {
        boxed(Css {
            store: Store::default(),
            stream: None,
            cache: None,
            write_offset: 0,
            write_header: true,
            complete: true,
            feed_failed: false,
        })
    }
}
/// # Safety
/// Handle is null or an exclusively owned live result of xp_css_create; destroy once.
#[no_mangle]
pub unsafe extern "C" fn xp_css_destroy(handle: *mut Css) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}
/// # Safety
/// Handle must be exclusively borrowed and live.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_clear(handle: *mut Css) {
    let h = &mut *handle;
    h.store.clear();
    h.stream = None;
    h.cache = None;
    h.write_offset = 0;
    h.write_header = true;
    h.feed_failed = false;
}
/// # Safety
/// Handle is live and exclusive. Input points to len readable bytes, or null with zero len.
/// end marks the stylesheet boundary; 0/1/2 are Complete/Partial/Error.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_feed(handle: *mut Css, data: *const u8, len: usize, end: u8) -> u8 {
    feed(handle, data, len, end, ptr::null(), b"")
}
/// # Safety
/// Same as xp_css_feed; diagnostics is null or borrowed for this call only.
/// Its callback must not reenter Rust or retain borrowed pointers.
pub(crate) unsafe fn feed(
    handle: *mut Css,
    data: *const u8,
    len: usize,
    end: u8,
    diagnostics: *const css::NativeDiagnostics,
    path: &[u8],
) -> u8 {
    let diagnostics = diagnostics.as_ref().copied().unwrap_or_default();
    let report = |event: Diagnostic, a: usize, b: usize| {
        if let Some(send) = diagnostics.diagnostic {
            send(diagnostics.ctx, event as u32, a as u32, b as u32, 0, 0)
        }
    };
    let diagnostics = Diagnostics(Some(&report));
    let h = &mut *handle;
    if h.feed_failed {
        if end != 0 {
            h.feed_failed = false;
        }
        return css::ParseResult::Partial as u8;
    }
    if h.stream.is_none() {
        let Some(mut stream) = boxed(Stream::default()) else {
            diagnostics.emit(Diagnostic::ScratchOom, 0, 0);
            h.feed_failed = end == 0;
            h.store.stop_growth();
            return css::ParseResult::Partial as u8;
        };
        if stream.prepare().is_err() {
            diagnostics.emit(Diagnostic::ScratchOom, 0, 0);
            h.feed_failed = end == 0;
            h.store.stop_growth();
            return css::ParseResult::Partial as u8;
        }
        h.stream = Some(stream);
    }
    let stream = h.stream.as_mut().unwrap();
    stream.feed_source(&mut h.store, bytes(data, len), &diagnostics, path);
    if end != 0 {
        let result = stream.finish_with_diagnostics(&mut h.store, &diagnostics);
        h.stream = None;
        result as u8
    } else {
        0
    }
}
/// # Safety
/// Handle and all slices are borrowed for the call. Ancestors point to count valid records.
/// out points to a writable StyleView, disjoint from all inputs and the handle.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_resolve(
    handle: *const Css,
    tag: Slice,
    classes: Slice,
    id: Slice,
    ancestors: *const css::Ancestor,
    count: usize,
    first: u8,
    out: *mut css::StyleView,
) -> u8 {
    let ancestors = if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(ancestors, count)
    };
    let style = (&*handle).store.resolve(
        tag.bytes(),
        classes.bytes(),
        id.bytes(),
        ancestors,
        first != 0,
    );
    write_view(style, out)
}
/// # Safety
/// The input slice is readable and output is a writable, disjoint StyleView.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_inline(
    data: *const u8,
    len: usize,
    out: *mut css::StyleView,
) -> u8 {
    write_view(css::inline(bytes(data, len)), out)
}
unsafe fn write_view(style: css::Style, out: *mut css::StyleView) -> u8 {
    let Some(view) = style.view() else {
        return 0;
    };
    out.write(view);
    1
}
/// # Safety
/// Slices are readable and out points to a writable Ancestor disjoint from them.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_ancestor(
    tag: Slice,
    classes: Slice,
    id: Slice,
    out: *mut css::Ancestor,
) {
    out.write(css::ancestor(tag.bytes(), classes.bytes(), id.bytes()));
}
/// # Safety
/// Handle is live and borrowed for the call.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_rule_count(handle: *const Css) -> usize {
    (&*handle).store.rule_count()
}
/// # Safety
/// Handle is live and borrowed for the call.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_has_first_letter(handle: *const Css) -> u8 {
    u8::from((&*handle).store.has_first_letter())
}
/// # Safety
/// Handle is live/exclusive. order has count writable u16s, disjoint from the handle.
/// count equals rule_count; no store mutation until serialization ends.
pub(crate) unsafe fn cache_write_begin(
    handle: *mut Css,
    complete: u8,
    order: *mut u16,
    count: usize,
) -> i32 {
    let h = &mut *handle;
    h.write_header = true;
    h.write_offset = 0;
    h.complete = complete != 0;
    let order = if count == 0 {
        &mut []
    } else {
        core::slice::from_raw_parts_mut(order, count)
    };
    h.store.cache_order(order).map_or_else(error, |()| 0)
}
/// # Safety
/// Handle is live/exclusive; out has cap writable bytes; written points to usize.
/// Outputs must not overlap each other, order, or the handle. cap >= CACHE_BUFFER_BYTES.
/// order has count readable u16s from write_begin, unchanged. Zero written means done.
pub(crate) unsafe fn cache_write(
    handle: *mut Css,
    order: *const u16,
    count: usize,
    out: *mut u8,
    cap: usize,
    written: *mut usize,
) -> i32 {
    let h = &mut *handle;
    *written = 0;
    if cap < CACHE_BUFFER_BYTES || count != h.store.rule_count() {
        return 2;
    }
    let out = core::slice::from_raw_parts_mut(out, cap);
    if h.write_header {
        out[0] = CACHE_VERSION;
        out[1] = u8::from(!h.complete);
        out[2..4].copy_from_slice(&(h.store.rule_count() as u16).to_le_bytes());
        *written = 4;
        h.write_header = false;
        return 0;
    }
    if h.write_offset == count {
        return 0;
    }
    match h.store.cache_record(*order.add(h.write_offset), out) {
        Ok(n) => {
            *written = n;
            h.write_offset += 1;
            0
        }
        Err(e) => error(e),
    }
}
impl CacheReader {
    pub(crate) fn new(diagnostics: &Diagnostics) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(CACHE_BUFFER_BYTES).is_err() {
            diagnostics.emit(Diagnostic::CacheScratchOom, 1, 0);
            return Err(Error::OutOfMemory);
        }
        Ok(Self {
            bytes,
            header: None,
        })
    }

    pub(crate) fn feed(
        &mut self,
        store: &mut Store,
        input: &[u8],
        diagnostics: &Diagnostics,
    ) -> Result<(), Error> {
        for &byte in input {
            let Some(header) = &mut self.header else {
                self.bytes.push(byte);
                if let [version, flags, low, high] = self.bytes[..] {
                    if flags > 1 {
                        diagnostics.emit(Diagnostic::CacheFlags, usize::from(flags), 0);
                    }
                    if version != CACHE_VERSION || flags > 1 {
                        return Err(Error::Invalid);
                    }
                    let expected = usize::from(u16::from_le_bytes([low, high]));
                    store.cache_begin_with_diagnostics(expected, diagnostics)?;
                    self.header = Some(Header {
                        partial: flags == 1,
                        expected,
                        read: 0,
                    });
                    self.bytes.clear();
                }
                continue;
            };
            if header.read == header.expected {
                return Err(Error::Invalid);
            }
            self.bytes.push(byte);
            let Some((length, record)) = self.bytes.split_first_chunk() else {
                continue;
            };
            let length = usize::from(u16::from_le_bytes(*length));
            if length == 0 || length > MAX_CACHE_KEY_BYTES {
                diagnostics.emit(Diagnostic::CacheSelectorLength, length, 0);
                return Err(Error::Invalid);
            }
            if record.len() == length + WIRE_BYTES {
                let (selector, style) = record.split_at(length);
                store.cache_insert_with_diagnostics(selector, style, diagnostics)?;
                header.read += 1;
                self.bytes.clear();
            }
        }
        Ok(())
    }

    /// Whether the file says that it holds only a part of the rules.
    pub(crate) fn finish(self, diagnostics: &Diagnostics) -> Result<bool, Error> {
        match self.header {
            Some(header) if header.read == header.expected && self.bytes.is_empty() => {
                Ok(header.partial)
            }
            Some(_) => Err(Error::Invalid),
            None => {
                let flags = self.bytes.get(1).copied();
                if flags.is_none_or(|flags| flags > 1) {
                    let flags = usize::from(flags.unwrap_or(0));
                    diagnostics.emit(Diagnostic::CacheFlags, flags, 0);
                }
                Err(Error::Invalid)
            }
        }
    }
}

/// # Safety
/// Handle is live/exclusive. Input is borrowed readable bytes. First call after clear starts
/// a cache; end validates the complete file. Returns 0 complete, 1 OOM, 2 invalid.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_cache_read(
    handle: *mut Css,
    data: *const u8,
    len: usize,
    end: u8,
) -> i32 {
    cache_read(handle, data, len, end, ptr::null_mut())
}
/// # Safety
/// Same as xp_css_cache_read; diagnostic is null or writable, aligned and disjoint.
/// Returns one failure detail (event zero when none); no callback crosses into C++.
pub(crate) unsafe fn cache_read(
    handle: *mut Css,
    data: *const u8,
    len: usize,
    end: u8,
    diagnostic: *mut CacheDiagnostic,
) -> i32 {
    if let Some(out) = diagnostic.as_mut() {
        *out = CacheDiagnostic::default();
    }
    let detail = core::cell::Cell::new(CacheDiagnostic::default());
    let report = |event: Diagnostic, a: usize, b: usize| {
        detail.set(CacheDiagnostic {
            event: event as u32,
            a: a as u32,
            b: b as u32,
        })
    };
    let diagnostics = Diagnostics(Some(&report));
    let h = &mut *handle;
    let result = (|| {
        if h.cache.is_none() {
            h.store.clear();
            let reader = CacheReader::new(&diagnostics)?;
            h.cache = boxed(reader);
            if h.cache.is_none() {
                diagnostics.emit(Diagnostic::CacheScratchOom, 1, 0);
            }
        }
        let reader = h.cache.as_mut().ok_or(Error::OutOfMemory)?;
        reader.feed(&mut h.store, bytes(data, len), &diagnostics)?;
        if end != 0 {
            h.cache.take().ok_or(Error::Invalid)?.finish(&diagnostics)?;
        }
        Ok(())
    })();
    if let Some(out) = diagnostic.as_mut() {
        *out = detail.take();
    }
    if result.is_err() || end != 0 {
        h.cache = None;
    }
    match result {
        Ok(()) => 0,
        Err(e) => {
            h.store.clear();
            error(e)
        }
    }
}

// Host oracles retain direct codec access without a firmware ABI.
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_test_cache_write_begin(
    h: *mut Css,
    complete: u8,
    order: *mut u16,
    count: usize,
) -> i32 {
    cache_write_begin(h, complete, order, count)
}
#[cfg(not(target_os = "none"))]
#[no_mangle]
pub unsafe extern "C" fn xp_css_test_cache_write(
    h: *mut Css,
    order: *const u16,
    count: usize,
    out: *mut u8,
    cap: usize,
    written: *mut usize,
) -> i32 {
    cache_write(h, order, count, out, cap, written)
}
