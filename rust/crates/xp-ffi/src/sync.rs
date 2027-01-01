extern crate alloc;
#[cfg(not(crust_shipping))]
use alloc::alloc::{alloc, dealloc};
#[cfg(not(crust_shipping))]
use core::{alloc::Layout, ffi::c_void, ptr};
use xp_core::sync::mapping::Span;
#[cfg(not(crust_shipping))]
use xp_core::sync::{
    document,
    mapping::{self, Position, Query, Rich},
    reverse::Reverse,
    xpath::{Mode, XPath},
};
unsafe fn bytes<'a>(s: Span) -> &'a [u8] {
    if s.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(s.data, s.len)
    }
}
/// # Safety
/// All spans have `len` readable bytes. Returned spans borrow their inputs.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_filename(path: Span) -> Span {
    Span::new(document::filename(bytes(path)))
}
/// # Safety
/// The callback accepts ctx and returns the number of bytes hashed for each sample.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_samples(
    ctx: *mut c_void,
    size: usize,
    read: unsafe extern "C" fn(*mut c_void, usize, usize) -> usize,
) -> usize {
    document::samples(ctx, size, read)
}
/// # Safety
/// The two position pointers are readable for this synchronous call.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_compare(
    l: *const Position,
    lp: f32,
    r: *const Position,
    rp: f32,
) -> u8 {
    mapping::compare(&*l, lp, &*r, rp)
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Event {
    event: mapping::Event,
    text: Span,
}
// XpSyncMapEvent in xp_ffi.h is flat. Keep every field at its C offset.
#[cfg(not(crust_shipping))]
const _: () = {
    use core::mem::{offset_of, size_of};
    let word = size_of::<usize>();
    assert!(offset_of!(Event, event.id) == 0);
    assert!(offset_of!(Event, event.a) == 4);
    assert!(offset_of!(Event, event.b) == 8);
    assert!(offset_of!(Event, event.c) == 12);
    assert!(offset_of!(Event, event.d) == 16);
    assert!(offset_of!(Event, event.ratio) == 20);
    assert!(offset_of!(Event, event.target) == 24);
    assert!(offset_of!(Event, event.total) == 24 + word);
    assert!(offset_of!(Event, text.data) == 24 + 2 * word);
    assert!(offset_of!(Event, text.len) == 24 + 3 * word);
    assert!(size_of::<Event>() == 24 + 4 * word);
};
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Services {
    pub ctx: *mut c_void,
    pub query: unsafe extern "C" fn(*mut c_void, u32, i32, usize, Span) -> i64,
    pub stream: unsafe extern "C" fn(*mut c_void, i32, *mut Reverse) -> u8,
    pub diagnose: Option<unsafe extern "C" fn(*mut c_void, *const Position, *const Event)>,
}
#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct SaveServices {
    pub services: Services,
    pub progress: unsafe extern "C" fn(*mut c_void, i32, f32) -> f32,
    // Modes: paragraph, visible offset, progress. The callback stores the output string.
    pub xpath: unsafe extern "C" fn(*mut c_void, i32, u32, u32, f32) -> u8,
    pub append: unsafe extern "C" fn(*mut c_void, Span),
}

// Constructed only at the synchronous C entries below. The caller keeps
// the context live and accepts borrowed arguments for each callback.
#[cfg(not(crust_shipping))]
struct Legacy<'a, T> {
    services: &'a Services,
    output: T,
}
#[cfg(not(crust_shipping))]
impl<T> mapping::Mapping for Legacy<'_, T> {
    fn q(&mut self, q: Query, spine: i32, arg: usize, text: &[u8]) -> i64 {
        let s = self.services;
        unsafe { (s.query)(s.ctx, q as u32, spine, arg, Span::new(text)) }
    }
    fn read(&mut self, spine: i32, reverse: &mut Reverse) -> bool {
        let s = self.services;
        unsafe { (s.stream)(s.ctx, spine, reverse) != 0 }
    }
    fn diagnose(&mut self, position: &Position, event: mapping::Event, text: &[u8]) {
        if let Some(f) = self.services.diagnose {
            let event = Event {
                event,
                text: Span::new(text),
            };
            unsafe { f(self.services.ctx, position, &event) };
        }
    }
}
#[cfg(not(crust_shipping))]
impl mapping::Saving for Legacy<'_, &SaveServices> {
    fn progress(&mut self, spine: i32, fraction: f32) -> f32 {
        unsafe { (self.output.progress)(self.services.ctx, spine, fraction) }
    }
    fn xpath(&mut self, spine: i32, mode: u32, n: u32, ratio: f32) -> bool {
        unsafe { (self.output.xpath)(self.services.ctx, spine, mode, n, ratio) != 0 }
    }
    fn append(&mut self, data: &[u8]) {
        unsafe { (self.output.append)(self.services.ctx, Span::new(data)) }
    }
}
/// # Safety
/// Services and spans are valid for this synchronous call; out is writable.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_map(
    s: *const Services,
    path: Span,
    pct: f32,
    current: i32,
    pages: i32,
    fallback: i32,
    out: *mut Position,
) {
    out.write(mapping::map(
        &mut Legacy {
            services: &*s,
            output: (),
        },
        bytes(path),
        pct,
        current,
        pages,
        fallback,
    ));
}
/// # Safety
/// Same contract as xp_sync_map. Returns zero without writing out on missing layout.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_rich(
    s: *const Services,
    r: *const Rich,
    path: Span,
    tried: u8,
    out: *mut Position,
) -> u8 {
    match mapping::rich(
        &mut Legacy {
            services: &*s,
            output: (),
        },
        &*r,
        bytes(path),
        tried != 0,
    ) {
        Some(p) => {
            out.write(p);
            1
        }
        None => 0,
    }
}
/// # Safety
/// Services and position are valid for this call. Callbacks do not retain borrowed spans.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_save(s: *const SaveServices, p: *const Position) -> f32 {
    mapping::save(
        &mut Legacy {
            services: &(*s).services,
            output: &*s,
        },
        &*p,
    )
}
/// # Safety
/// The reverse pointer is exclusively borrowed during its stream callback.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_reverse_feed(
    r: *mut Reverse,
    data: Span,
    entity: unsafe extern "C" fn(*const u8, usize) -> i32,
) {
    (*r).feed(bytes(data), Some(entity));
}
/// # Safety
/// out is writable. The returned handle has one owner and must be destroyed once.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_xpath_create(
    mode: u32,
    spine: i32,
    target: usize,
    out: *mut *mut XPath,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    out.write(ptr::null_mut());
    let mode = match mode {
        0 => Mode::Paragraph(target as u16),
        1 => Mode::Offset {
            target,
            inclusive: false,
        },
        2 => Mode::Offset {
            target,
            inclusive: true,
        },
        3 => Mode::Count,
        _ => return -1,
    };
    let p = alloc(Layout::new::<XPath>()).cast::<XPath>();
    if p.is_null() {
        return -2;
    }
    p.write(XPath::new(mode, spine));
    out.write(p);
    0
}
/// # Safety
/// Handle is live and exclusively borrowed, data is readable for its length.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_xpath_feed(p: *mut XPath, data: Span, final_input: u8) -> u32 {
    (*p).feed(bytes(data), final_input != 0)
}
/// # Safety
/// Handle is live. The output span expires at the next feed or destroy call.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_xpath_output(p: *const XPath) -> Span {
    Span::new((*p).output())
}
/// # Safety
/// Handle is live.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_xpath_count(p: *const XPath) -> usize {
    (*p).count()
}
/// # Safety
/// Handle is null or the sole live owner; no borrows survive destruction.
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_sync_xpath_destroy(p: *mut XPath) {
    if !p.is_null() {
        ptr::drop_in_place(p);
        dealloc(p.cast(), Layout::new::<XPath>());
    }
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub extern "C" fn xp_sync_xpath_target(total: usize, progress: f32) -> usize {
    let product = progress.clamp(0.0, 1.0) * total as f32;
    let n = product as usize;
    let ceiling = if (n as f32) < product {
        n.saturating_add(1)
    } else {
        n
    };
    ceiling.min(total).max(1)
}
use xp_core::sync::credentials;
/// # Safety
/// Span is readable; prefix is writable. Returned span borrows input or static storage.
#[no_mangle]
pub unsafe extern "C" fn xp_sync_base_url(input: Span, prefix: *mut u8) -> Span {
    let (url, http) = credentials::base_url(bytes(input));
    prefix.write(u8::from(http));
    Span::new(url)
}

mod account;
pub use account::SyncRecord;
pub(crate) use account::{
    capabilities, clippings, filename, history_filename, on_sleep, options, progress, smart,
};

#[no_mangle]
pub extern "C" fn xp_ko_storage() -> *mut SyncRecord {
    &raw mut account::ACCOUNT
}

pub(crate) mod protocol;
#[no_mangle]
pub extern "C" fn xp_ko_login(create: bool) -> u32 {
    protocol::login(create)
}
#[no_mangle]
pub extern "C" fn xp_sync_error_string(error: u32) -> *const core::ffi::c_char {
    protocol::error_string(error).as_ptr().cast()
}
