//! Synchronous event I/O. No borrow of a file or SDK reply escapes its owner.
use super::*;
use crate::{app::abi::Text, library::builder};
use bytes::Bytes;
use core::ptr::{null, null_mut};
type Context = *mut c_void;

#[repr(C, align(8))]
struct Storage<const N: usize>([MaybeUninit<usize>; N]);

unsafe extern "C" {
    safe fn xp_event_now() -> u32;
    fn xp_event_table() -> *const [Subscriber; MAX_EVENT_PLUGINS];
    fn xp_event_file(storage: Context, path: *const c_char, limit: usize) -> Span;
    fn xp_event_write(path: *const c_char, data: Span) -> bool;
    fn xp_event_exists(path: *const c_char) -> bool;
    fn xp_event_remove(path: *const c_char);
    fn xp_event_rename(from: *const c_char, to: *const c_char) -> bool;
    fn xp_event_denied(path: *const c_char, manifest: bool);
    fn xp_event_restore_error(path: *const c_char);
    fn xp_event_finished(sub: &Subscriber, rewrite_error: bool, stalled: bool);
    fn xp_event_commit(path: *const c_char);
    fn xp_event_library(storage: Context, dirty: *mut *mut u8) -> *const builder::LibraryIo;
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
pub(super) fn read<T>(path: &Bytes, limit: usize, visit: impl FnOnce(&mut [u8]) -> T) -> Option<T> {
    let mut file = File(Storage([MaybeUninit::uninit(); 8]));
    // SAFETY: the adapter constructs the string even on failure. It lends
    // exclusive bytes until drop, and visit cannot return their lifetime.
    unsafe {
        let raw = xp_event_file(core::ptr::from_mut(&mut file).cast(), path.ptr(), limit);
        if raw.data.is_null() {
            None
        } else {
            Some(visit(core::slice::from_raw_parts_mut(
                raw.data.cast_mut(),
                raw.len,
            )))
        }
    }
}
pub(super) fn write(path: &Bytes, data: &[u8]) -> bool {
    // SAFETY: the terminated path and payload are borrowed only for this write.
    unsafe { xp_event_write(path.ptr(), Span::new(data)) }
}
pub(super) fn exists(path: &Bytes) -> bool {
    // SAFETY: Bytes keeps the terminated path alive for the call.
    unsafe { xp_event_exists(path.ptr()) }
}
pub(super) fn remove(path: &Bytes) {
    // SAFETY: Bytes keeps the terminated path alive for the call.
    unsafe { xp_event_remove(path.ptr()) }
}
pub(super) fn rename(from: &Bytes, to: &Bytes) -> bool {
    // SAFETY: both terminated paths are borrowed until rename returns.
    unsafe { xp_event_rename(from.ptr(), to.ptr()) }
}
pub(super) fn denied(path: &Bytes, manifest: bool) {
    // SAFETY: logging consumes the terminated path synchronously.
    unsafe { xp_event_denied(path.ptr(), manifest) }
}
pub(super) fn restore_error(path: &Bytes) {
    // SAFETY: logging consumes the terminated path synchronously.
    unsafe { xp_event_restore_error(path.ptr()) }
}
#[inline(never)]
pub(super) fn commit(path: &Bytes, book: bool) {
    // SAFETY: the library loan uses the same aligned storage as the Home
    // rebuild. Its exclusive dirty flag is returned before storage expires.
    unsafe {
        xp_event_commit(path.ptr());
        if book {
            const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
            let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
            let p = storage.as_mut_ptr().cast();
            let mut dirty = null_mut();
            let io = xp_event_library(p, &mut dirty);
            builder::dirty(&*io, &mut *dirty, 1);
            xp_event_library(p, null_mut());
        }
    }
}
pub(super) struct Budget {
    attempts: usize,
    max: usize,
    start: u32,
    limit: u32,
}
impl Budget {
    fn available(&self) -> bool {
        (self.max == 0 || self.attempts < self.max)
            && (self.limit == 0 || xp_event_now().wrapping_sub(self.start) < self.limit)
    }
    pub fn begin(&mut self) -> Result<(), Error> {
        if !self.available() {
            return Err(Error::Limit);
        }
        self.attempts = self.attempts.wrapping_add(1);
        Ok(())
    }
}

pub(crate) fn after_join() {
    drain_all(true, DRAIN_LINES, 0, 0)
}
#[inline(never)]
pub(crate) fn before_sleep() {
    drain_all(true, DRAIN_LINES, 4, 15000)
}

fn queue(sub: &Subscriber) -> Result<Bytes, Error> {
    Bytes::join(&[zbytes(&sub.dir), b"/events.jsonl"])
}
#[inline(never)]
pub(crate) fn wants_connect() -> bool {
    // SAFETY: the app task serializes refresh and this synchronous probe.
    let table = unsafe { &*xp_event_table() };
    table.iter().any(|sub| {
        sub.name[0] != 0
            && sub.connect_mask != 0
            && queue(sub)
                .ok()
                .and_then(|p| {
                    read(&p, MAX_OUTBOX_BYTES + MAX_EVENT_LINE, |raw| {
                        matches_queue(sub, raw)
                    })
                })
                .unwrap_or(false)
    })
}

/// # Safety
/// Only the loop task may drain, with subscriptions stable until return.
#[no_mangle]
pub unsafe extern "C" fn xp_event_drain(display: bool, lines: usize, max: usize, limit: u32) {
    drain_all(display, lines, max, limit)
}

#[inline(never)]
fn drain_all(display: bool, mut lines: usize, max: usize, limit: u32) {
    let mut budget = Budget {
        attempts: 0,
        max,
        start: if limit != 0 { xp_event_now() } else { 0 },
        limit,
    };
    // SAFETY: subscriptions are static and refreshed only between loop calls.
    let table = unsafe { &*xp_event_table() };
    for sub in table {
        if lines == 0 {
            break;
        }
        if sub.name[0] == 0 || !budget.available() {
            continue;
        }
        let Ok(path) = queue(sub) else { continue };
        if !exists(&path) {
            continue;
        }
        read(&path, MAX_OUTBOX_BYTES + MAX_EVENT_LINE, |raw| {
            let mut outbox = delivery::Outbox::default();
            match outbox.open(zbytes(&sub.dir)) {
                Ok(true) => (),
                Ok(false) => return remove(&path),
                Err(_) => return,
            }
            let mut pos = 0;
            let mut stalled = false;
            while pos < raw.len() && lines > 0 {
                let rest = &raw[pos..];
                let len = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                if len != 0 {
                    if !budget.available() {
                        stalled = true;
                        break;
                    }
                    let Ok(message) = outbox.deliver(&rest[..len], &mut budget, display) else {
                        stalled = true;
                        break;
                    };
                    lines -= 1;
                    if let Some(message) = message {
                        // SAFETY: delivery and HTTP frames have returned. The popup
                        // borrows the terminated message on the loop task only.
                        unsafe {
                            crate::app::plugin_message(Text {
                                data: message.ptr().cast(),
                                len: c_prefix(&message).len(),
                            })
                        }
                    }
                }
                pos += len + 1;
            }
            let mut failed = false;
            if pos >= raw.len() && !stalled {
                remove(&path)
            } else if pos > 0 {
                failed = !write(&path, c_prefix(&raw[pos..]));
            }
            // SAFETY: the subscriber is live until the whole drain returns.
            unsafe { xp_event_finished(sub, failed, stalled) }
        });
    }
}

#[repr(transparent)]
pub(super) struct Exchange(Storage<{ EXCHANGE_WORDS + 40 }>);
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
pub(super) fn with_exchange(
    count: usize,
    run: impl FnOnce(&mut Exchange) -> Result<i32, Error>,
) -> Result<i32, Error> {
    let mut storage = Exchange(Storage([MaybeUninit::uninit(); EXCHANGE_WORDS + 40]));
    // SAFETY: C++ checks the size and alignment. Drop pairs this placement new.
    unsafe { xp_event_request(core::ptr::from_mut(&mut storage).cast(), count) }
    run(&mut storage)
}
impl Exchange {
    pub fn header(&mut self, key: &Bytes, value: &Bytes) {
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
        // SAFETY: C++ borrows the method, body and destination only during
        // send. The token view is copied before Drop releases the response.
        unsafe {
            if !xp_event_prepare(
                ptr,
                Span::new(url),
                method.ptr(),
                Span::new(body),
                dest.map_or(null(), Bytes::ptr),
                budget.start,
                budget.limit,
                ops.as_mut_ptr(),
            ) {
                return Ok(-1);
            }
            let ops = ops.assume_init_ref();
            let mut view = MaybeUninit::uninit();
            let status = xp_plugin_exchange(
                &*ops.leaves,
                ops.ctx,
                ops.send,
                ops.close,
                Span::new(mint.as_ref().map_or(&[], |(path, _)| &path[..])),
                if mint.is_some() {
                    view.as_mut_ptr()
                } else {
                    null_mut()
                },
            );
            if let Some((_, out)) = mint {
                if status >= 0 {
                    *out = Bytes::variant(view.assume_init().value())?;
                }
            }
            Ok(status)
        }
    }
}
unsafe fn variant(files: &Files, value: Value<'_>, out: Context) {
    if let Some(number) = value.integer() {
        (files.number)(out, number);
    } else {
        files.append_text(out, value);
    }
}

type Fields = unsafe extern "C" fn(Context, bool, usize) -> Context;
type Field = unsafe extern "C" fn(Context, bool) -> Context;

unsafe fn read_fields(
    input: &Inputs,
    ctx: Context,
    path: *const c_void,
    metadata: bool,
    read: ReadToken,
    fields: Fields,
    field: Field,
) -> Option<Context> {
    let files = &*input.files;
    let raw = read(path, input.buffer);
    if !raw.data.is_null() {
        let parsed = if metadata {
            sidecar::parse(core::slice::from_raw_parts_mut(
                raw.data.cast_mut(),
                raw.len,
            ))
        } else {
            Value::parse(raw.bytes(), xp_core::json::reader::MAX_DEPTH)
        };
        if let Ok(value) = parsed {
            let pairs = fields(ctx, metadata, value.count_entries());
            for (key, item) in value.legacy_pairs() {
                files.append_text(field(pairs, true), key);
                variant(files, item, field(pairs, false));
            }
            (files.release)(input.buffer);
            return Some(pairs);
        }
    }
    (files.release)(input.buffer);
    None
}

#[repr(C)]
pub struct Transport {
    leaves: *const crate::http_transfer::Leaves,
    ctx: Context,
    send: SendRequest,
    close: unsafe extern "C" fn(Context, *const Response),
    token_path: Span,
}
unsafe fn send(ops: &Transport, mint: bool, files: &Files, minted: Context) -> i32 {
    let mut token = MaybeUninit::uninit();
    let mut status = xp_plugin_exchange(
        &*ops.leaves,
        ops.ctx,
        ops.send,
        ops.close,
        ops.token_path,
        if mint { token.as_mut_ptr() } else { null_mut() },
    );
    if mint && status >= 0 {
        variant(files, token.assume_init().value(), minted);
        if (files.view)(minted).len == 0 {
            status = -1;
        }
    }
    status
}

#[repr(C)]
pub struct CatalogAuth {
    ctx: Context,
    minted: Context,
    read: ReadToken,
    clear: unsafe extern "C" fn(Context, bool),
    fields: Fields,
    field: Field,
    prepare: unsafe extern "C" fn(Context, Context, *mut Transport) -> bool,
    release: unsafe extern "C" fn(Context, Context),
    adopt: unsafe extern "C" fn(Context),
}

impl CatalogAuth {
    unsafe fn config(&self, input: &Inputs) {
        (self.clear)(self.ctx, false);
        if (*input.files).allowed(input.buffer, input.config_file, true) {
            read_fields(
                input,
                self.ctx,
                input.config_file,
                false,
                self.read,
                self.fields,
                self.field,
            );
        }
    }

    #[inline(never)]
    unsafe fn mint(&self, files: &Files) -> bool {
        let mut storage = MaybeUninit::<Storage<EXCHANGE_WORDS>>::uninit();
        let ptr = storage.as_mut_ptr().cast();
        let mut ops = MaybeUninit::uninit();
        if !(self.prepare)(self.ctx, ptr, ops.as_mut_ptr()) {
            return false;
        }
        let status = send(ops.assume_init_ref(), true, files, self.minted);
        (self.release)(self.ctx, ptr);
        status >= 0
    }
}

/// # Safety
/// All native strings, session and request storage live through this call.
/// The response backs the token view until release. Only adopt moves the token.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_catalog_credentials(
    input: &Inputs,
    auth: &CatalogAuth,
    password: bool,
    previous: *const i32,
) -> bool {
    catalog_credentials(input, auth, password, previous) == Ok(true)
}

/// xp_plugin_catalog_credentials for the Rust catalog; Err when the new
/// token document could not be allocated after a successful grant. The
/// token is then neither written nor adopted.
///
/// # Safety
/// As xp_plugin_catalog_credentials.
pub(crate) unsafe fn catalog_credentials(
    input: &Inputs,
    auth: &CatalogAuth,
    password: bool,
    previous: *const i32,
) -> Result<bool, ()> {
    if previous.is_null() {
        auth.config(input);
        (auth.clear)(auth.ctx, true);
        if load_token(input, auth.read) {
            return Ok(true);
        }
    } else if !matches!(*previous, 401 | 403) {
        return Ok(false);
    }
    if !password {
        return Ok(false);
    }
    // A missed initial token still reloads config before expanding the grant.
    auth.config(input);
    let files = &*input.files;
    if !auth.mint(files) {
        return Ok(false);
    }
    match xp_plugin_save_token(
        files,
        input.buffer,
        input.token_file,
        input.token_path,
        (files.view)(auth.minted),
    ) {
        TokenSave::Saved => {}
        TokenSave::Failed => return Ok(false),
        TokenSave::Memory => return Err(()),
    }
    (auth.adopt)(auth.ctx);
    Ok(true)
}

#[cfg(all(test, feature = "app-test"))]
#[path = "catalog_fixture.rs"]
pub(crate) mod catalog_fixture;

#[cfg(any(all(test, feature = "app-test"), not(feature = "app-test")))]
#[path = "catalog/mod.rs"]
pub(crate) mod catalog;
