// SAFETY(unsafe_code): HAL file buffers and SDK exchanges borrow pinned C++ objects for one synchronous call.
use super::*;
use crate::app::abi::Text;

unsafe extern "C" {
    safe fn xp_event_now() -> u32;
    // SAFETY: returning the static address neither reads nor borrows the table.
    pub(in crate::plugin) safe fn xp_event_table() -> *const [Subscriber; MAX_EVENT_PLUGINS];
    fn xp_event_file(storage: Context, path: *const c_char, limit: usize) -> Span;
    fn xp_event_write(path: *const c_char, data: Span) -> bool;
    fn xp_event_exists(path: *const c_char) -> bool;
    fn xp_event_remove(path: *const c_char);
    fn xp_event_rename(from: *const c_char, to: *const c_char) -> bool;
    #[cfg(not(target_os = "none"))]
    fn xp_event_denied(path: *const c_char, manifest: bool);
    #[cfg(not(target_os = "none"))]
    fn xp_event_restore_error(path: *const c_char);
    #[cfg(not(target_os = "none"))]
    safe fn xp_event_finished(sub: &Subscriber, rewrite_error: bool, stalled: bool);
    fn xp_event_request(storage: Context, headers: usize);
    fn xp_event_header(storage: Context, key: Span, value: Span);
    fn xp_event_prepare(
        storage: Context,
        url: Span,
        method: *const c_char,
        body: Span,
        dest: *const c_char,
        start: u32,
        limit: u32,
        ops: *mut Transport,
    ) -> bool;
    fn xp_event_release(storage: Context);
}

#[repr(transparent)]
struct File(Storage<8>);
impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: read constructed a native string here, and its borrow has ended.
        unsafe {
            xp_event_file(core::ptr::from_mut(self).cast(), null(), 0);
        }
    }
}
pub(in super::super) fn read<T>(
    path: &Bytes,
    limit: usize,
    visit: impl FnOnce(&mut [u8]) -> T,
) -> Option<T> {
    read_path(path.ptr(), limit, visit)
}
pub(in crate::plugin) fn read_manifest<T>(
    path: &CStr,
    visit: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    read_path(path.as_ptr(), 8192, |b| visit(b))
}
fn read_path<T>(
    path: *const c_char,
    limit: usize,
    visit: impl FnOnce(&mut [u8]) -> T,
) -> Option<T> {
    let mut file = File(Storage([MaybeUninit::uninit(); 8]));
    // SAFETY: the adapter constructs the string even on read failure.
    let raw = unsafe { xp_event_file(core::ptr::from_mut(&mut file).cast(), path, limit) };
    if raw.data.is_null() {
        return None;
    }
    // SAFETY: the string lends exclusive bytes until drop. The closure
    // cannot return a reference tied to the buffer.
    let bytes = unsafe { core::slice::from_raw_parts_mut(raw.data.cast_mut(), raw.len) };
    Some(visit(bytes))
}
pub(in super::super) fn write(path: &Bytes, data: &[u8]) -> bool {
    // SAFETY: the terminated path and payload are borrowed only for this write.
    unsafe { xp_event_write(path.ptr(), Span::new(data)) }
}
pub(in super::super) fn exists(path: &Bytes) -> bool {
    // SAFETY: Bytes keeps the terminated path alive for the call.
    unsafe { xp_event_exists(path.ptr()) }
}
pub(in super::super) fn remove(path: &Bytes) {
    // SAFETY: Bytes keeps the terminated path alive for the call.
    unsafe { xp_event_remove(path.ptr()) }
}
pub(in super::super) fn rename(from: &Bytes, to: &Bytes) -> bool {
    // SAFETY: both terminated paths are borrowed until rename returns.
    unsafe { xp_event_rename(from.ptr(), to.ptr()) }
}
pub(in super::super) fn denied(path: &Bytes, manifest: bool) {
    // SAFETY: logging consumes the terminated path synchronously.
    #[cfg(target_os = "none")]
    {
        crate::net_log::denied(path.ptr(), manifest)
    }
    #[cfg(not(target_os = "none"))]
    unsafe {
        xp_event_denied(path.ptr(), manifest)
    }
}
pub(in super::super) fn restore_error(path: &Bytes) {
    // SAFETY: logging consumes the terminated path synchronously.
    #[cfg(target_os = "none")]
    {
        crate::net_log::restore_error(path.ptr())
    }
    #[cfg(not(target_os = "none"))]
    unsafe {
        xp_event_restore_error(path.ptr())
    }
}

pub(super) fn now() -> u32 {
    xp_event_now()
}

pub(super) fn subscribers<T>(visit: impl FnOnce(&[Subscriber]) -> T) -> T {
    // SAFETY: the loop task serializes refresh and this synchronous visit.
    let table = unsafe { &*xp_event_table() };
    visit(table)
}
pub(super) fn toast(message: &Bytes) {
    let text = Text {
        data: message.ptr().cast(),
        len: c_prefix(message).len(),
    };
    // SAFETY: the popup borrows the terminated message on the loop task only.
    unsafe { crate::app::plugin_message(text) }
}
pub(super) fn finished(sub: &Subscriber, failed: bool, stalled: bool) {
    // SAFETY: the subscriber is live until the whole drain returns.
    #[cfg(target_os = "none")]
    {
        crate::net_log::finished(sub.name.as_ptr(), failed, stalled)
    }
    #[cfg(not(target_os = "none"))]
    xp_event_finished(sub, failed, stalled)
}
#[cfg_attr(target_os = "none", repr(transparent))]
#[cfg_attr(not(target_os = "none"), repr(C, align(16)))]
pub(in super::super) struct Exchange(Storage<{ EXCHANGE_WORDS + 28 }>);
impl Drop for Exchange {
    fn drop(&mut self) {
        // SAFETY: exchange constructs the request once and releases it here.
        unsafe { xp_event_release(core::ptr::from_mut(self).cast()) }
    }
}
// Construct at the final address. Neither SDK objects nor their callbacks
// escape the closure. Each expanded header is copied into its SDK owner
// immediately, so there is no second live header vector at TLS connect.
#[inline(never)]
pub(in super::super) fn with_exchange<T>(count: usize, run: impl FnOnce(&mut Exchange) -> T) -> T {
    let mut storage = Exchange(Storage([MaybeUninit::uninit(); EXCHANGE_WORDS + 28]));
    // SAFETY: C++ checks the size and alignment. Drop pairs this placement new.
    unsafe { xp_event_request(core::ptr::from_mut(&mut storage).cast(), count) }
    run(&mut storage)
}
impl Exchange {
    pub fn header(&mut self, key: &[u8], value: &[u8]) {
        // SAFETY: the initialized native request copies both spans synchronously.
        unsafe {
            xp_event_header(
                core::ptr::from_mut(self).cast(),
                Span::new(key),
                Span::new(value),
            )
        }
    }
    pub fn send(
        &mut self,
        url: &Bytes,
        method: &Bytes,
        body: &Bytes,
        budget: &Budget,
        dest: Option<&Bytes>,
        mint: Option<(&Bytes, &mut Bytes)>,
    ) -> Result<i32, Error> {
        let ptr = core::ptr::from_mut(self).cast();
        let mut ops = MaybeUninit::uninit();
        let destination = dest.map_or(null(), Bytes::ptr);
        let path = Span::new(mint.as_ref().map_or(&[], |(path, _)| &path[..]));
        let mut view = MaybeUninit::uninit();
        let output = if mint.is_some() {
            view.as_mut_ptr()
        } else {
            null_mut()
        };
        // SAFETY: the initialized native request borrows method, body and
        // destination only for this synchronous exchange.
        let ready = unsafe {
            xp_event_prepare(
                ptr,
                Span::new(url),
                method.ptr(),
                Span::new(body),
                destination,
                budget.start,
                budget.limit,
                ops.as_mut_ptr(),
            )
        };
        if !ready {
            return Ok(-1);
        }
        // SAFETY: prepare filled all native callbacks and leaves on success.
        let status = unsafe {
            let ops = ops.assume_init_ref();
            exchange_request(&*ops.leaves, ops.ctx, ops.send, ops.close, path, output)
        };
        if let Some((_, out)) = mint {
            if status >= 0 {
                // SAFETY: a successful grant initialized the borrowed token
                // view, whose backing response lives until Exchange drops.
                let token = unsafe { view.assume_init().value() };
                *out = Bytes::variant(token)?;
            }
        }
        Ok(status)
    }
}
