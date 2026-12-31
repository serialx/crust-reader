//! Synchronous event I/O. No borrow of a file or SDK reply escapes its owner.
use super::*;
use bytes::Bytes;
use core::ptr::{null, null_mut};
type Context = *mut c_void;

#[repr(C, align(8))]
struct Storage<const N: usize>([MaybeUninit<usize>; N]);

mod io;
pub(super) use io::{
    denied, exists, read, read_manifest, remove, rename, restore_error, with_exchange, write,
    xp_event_table, Exchange,
};

pub(super) struct Budget {
    attempts: usize,
    max: usize,
    start: u32,
    limit: u32,
}
impl Budget {
    fn available(&self) -> bool {
        (self.max == 0 || self.attempts < self.max)
            && (self.limit == 0 || io::now().wrapping_sub(self.start) < self.limit)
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
    io::subscribers(|table| {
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
        start: if limit != 0 { io::now() } else { 0 },
        limit,
    };
    io::subscribers(|table| {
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
                        let result = outbox.deliver(&rest[..len], &mut budget, display);
                        match &result {
                            Ok(Some(message)) => {
                                lines -= 1;
                                io::toast(message);
                            }
                            Ok(None) => lines -= 1,
                            Err(_) => {
                                stalled = true;
                                break;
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
                io::finished(sub, failed, stalled)
            });
        }
    });
}

#[cfg(not(crust_shipping))]
unsafe fn variant(files: &Files, value: Value<'_>, out: Context) {
    if let Some(number) = value.integer() {
        (files.number)(out, number);
    } else {
        files.append_text(out, value);
    }
}

#[cfg(not(crust_shipping))]
type Fields = unsafe extern "C" fn(Context, bool, usize) -> Context;
#[cfg(not(crust_shipping))]
type Field = unsafe extern "C" fn(Context, bool) -> Context;

#[cfg(not(crust_shipping))]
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
#[cfg(not(crust_shipping))]
unsafe fn send(ops: &Transport, mint: bool, files: &Files, minted: Context) -> i32 {
    let mut token = MaybeUninit::uninit();
    let mut status = exchange_request(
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

#[cfg(not(crust_shipping))]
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

#[cfg(not(crust_shipping))]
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
#[cfg(not(crust_shipping))]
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
#[cfg(not(crust_shipping))]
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

#[cfg(not(feature = "app-test"))]
#[path = "catalog/device.rs"]
pub mod device;

#[cfg(any(all(test, feature = "app-test"), not(feature = "app-test")))]
#[path = "catalog/mod.rs"]
pub(crate) mod catalog;
