//! One synchronous drain on the app task. Native objects live in caller
//! storage until the end of each subscriber, queue replay or request.
use super::*;
use crate::app::abi::Text;
use crate::json_slice::{xp_json_slice_count, xp_json_slice_pair, xp_json_slice_text};
use core::ptr::{null, null_mut};

use delivery::Outcome;

type Context = *mut c_void;
#[repr(C)]
struct Outbox {
    subscribers: *const [Subscriber; MAX_EVENT_PLUGINS],
    renderer: Context,
    available: unsafe extern "C" fn(Context) -> bool,
    file: unsafe extern "C" fn(Context, *const Subscriber, Context, Context) -> *const Drain,
    read: unsafe extern "C" fn(Context) -> Span,
    manifest: unsafe extern "C" fn(Context, Context, *mut Manifest) -> Span,
    release_manifest: unsafe extern "C" fn(Context, Context),
    handlers: unsafe extern "C" fn(Context) -> usize,
    inputs: unsafe extern "C" fn(Context, *mut Inputs),
    read_token: ReadToken,
    fields: unsafe extern "C" fn(Context, bool, usize) -> Context,
    field: unsafe extern "C" fn(Context, bool) -> Context,
    prefix: unsafe extern "C" fn(Context, bool),
    delivery: unsafe extern "C" fn(Context, Context, *const Inputs, *mut delivery::Delivery<'_>),
    toast: unsafe extern "C" fn(Context, bool) -> Span,
    transport: unsafe extern "C" fn(Context, Context, u32, *mut Transport) -> bool,
    connect: unsafe extern "C" fn(Context, *mut Connect),
    budget: unsafe extern "C" fn(Context, usize, u32),
}

extern "C" {
    static XP_PLUGIN_OUTBOX: Outbox;
}

#[repr(C, align(8))]
struct Storage<const N: usize>([MaybeUninit<usize>; N]);

pub(crate) fn after_join() {
    // The app owns the display and subscriptions. A regular join has no
    // attempt limit or deadline, only the shared four-line budget.
    unsafe { xp_plugin_drain_all(XP_PLUGIN_OUTBOX.renderer, DRAIN_LINES, null_mut()) }
}

// The native string is live only during the scan. A connected station skips it.
#[inline(never)]
pub(crate) unsafe fn wants_connect() -> bool {
    let ops = &XP_PLUGIN_OUTBOX;
    let mut storage = MaybeUninit::<Storage<SLEEP_WORDS>>::uninit();
    let ctx = storage.as_mut_ptr().cast();
    let mut scan = MaybeUninit::uninit();
    (ops.connect)(ctx, scan.as_mut_ptr());
    let wanted = xp_plugin_wants_connect(ops.subscribers, scan.as_ptr());
    (ops.connect)(ctx, null_mut());
    wanted
}

// Start the shared attempt clock after joining. Blocking DNS/TCP may outlast it.
#[inline(never)]
pub(crate) unsafe fn before_sleep() {
    let mut storage = MaybeUninit::<Storage<SLEEP_WORDS>>::uninit();
    let attempts = storage.as_mut_ptr().cast();
    (XP_PLUGIN_OUTBOX.budget)(attempts, 4, 15_000);
    xp_plugin_drain_all(XP_PLUGIN_OUTBOX.renderer, DRAIN_LINES, attempts);
}

/// # Safety
/// The caller serializes subscription changes. Non-null renderer and
/// attempt budget pointers must remain live until this drain returns.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_plugin_drain_all(
    renderer: Context,
    mut budget: usize,
    attempts: Context,
) {
    let ops = &XP_PLUGIN_OUTBOX;
    for sub in &*ops.subscribers {
        if budget == 0 {
            break;
        }
        if sub.name[0] != 0 && (ops.available)(attempts) {
            drain_file(sub, renderer, attempts, &mut budget);
        }
    }
}

// A toast is the deepest call of the loop task. It is drawn from here, between
// two passes over the queue: after its line and before the next request. Only
// the outbox itself is live then, not the parser, delivery or exchange frames.
#[inline(always)]
unsafe fn drain_file(sub: &Subscriber, renderer: Context, attempts: Context, budget: &mut usize) {
    let ops = &XP_PLUGIN_OUTBOX;
    let mut storage = MaybeUninit::<Storage<OUTBOX_WORDS>>::uninit();
    let ctx = storage.as_mut_ptr().cast();
    let file = &*(ops.file)(ctx, sub, renderer, attempts);
    let raw = open(ctx, file);
    if !raw.data.is_null() {
        let mut pos = 0;
        while replay(ctx, file, raw, &mut pos, budget) {
            let Span { data, len } = (ops.toast)(ctx, false);
            crate::app::plugin_message(Text { data, len });
            (ops.toast)(ctx, true);
        }
    }
    (ops.file)(ctx, null(), null_mut(), null_mut());
}

// Null data means there is nothing to replay.
#[inline(never)]
unsafe fn open(ctx: Context, file: &Drain) -> Span {
    let ops = &XP_PLUGIN_OUTBOX;
    let none = Span {
        data: null(),
        len: 0,
    };
    let raw = (ops.read)(ctx);
    if raw.data.is_null() || !load_manifest(ctx) {
        return none;
    }
    if (ops.handlers)(ctx) == 0 {
        (file.remove)(ctx);
        return none;
    }
    let mut input = MaybeUninit::uninit();
    (ops.inputs)(ctx, input.as_mut_ptr());
    let input = input.assume_init_ref();
    load_token(input, ops.read_token);
    if (*input.files).allowed(input.buffer, input.config_file, true) {
        fields(input, ctx, input.config_file, false);
    }
    raw
}

#[inline(never)]
unsafe fn load_manifest(ctx: Context) -> bool {
    let ops = &XP_PLUGIN_OUTBOX;
    let mut storage = MaybeUninit::<Storage<MANIFEST_WORDS>>::uninit();
    let scratch = storage.as_mut_ptr().cast();
    let mut output = MaybeUninit::uninit();
    let raw = (ops.manifest)(ctx, scratch, output.as_mut_ptr());
    if raw.data.is_null() {
        return false;
    }
    let parsed = Value::parse(raw.bytes(), xp_core::json::reader::MAX_DEPTH)
        .and_then(|root| manifest(root, output.assume_init_ref()));
    (ops.release_manifest)(ctx, scratch);
    parsed.is_ok()
}

// Delivers from pos up to the next toast or the end of the queue. True means a
// toast is ready and the caller must call again after drawing it.
#[inline(never)]
unsafe fn replay(
    file_ctx: Context,
    file: &Drain,
    raw: Span,
    pos: &mut usize,
    budget: &mut usize,
) -> bool {
    let ops = &XP_PLUGIN_OUTBOX;
    let mut input = MaybeUninit::uninit();
    (ops.inputs)(file_ctx, input.as_mut_ptr());
    let mut storage = MaybeUninit::<Storage<DELIVERY_WORDS>>::uninit();
    let ctx = storage.as_mut_ptr().cast();
    let mut services = MaybeUninit::uninit();
    (ops.delivery)(ctx, file_ctx, input.as_ptr(), services.as_mut_ptr());
    let toast = drain_lines(file_ctx, file, raw, pos, budget, services.assume_init_ref());
    (ops.delivery)(ctx, null_mut(), null(), null_mut());
    toast
}

/// # Safety
/// raw remains readable while callbacks run, pos and budget are exclusively writable.
unsafe fn drain_lines(
    ctx: Context,
    s: &Drain,
    raw: Span,
    pos: &mut usize,
    budget: &mut usize,
    delivery: &delivery::Delivery,
) -> bool {
    let raw = raw.bytes();
    let mut stalled = false;
    while *pos < raw.len() && *budget > 0 {
        let line = &raw[*pos..];
        let len = line.iter().position(|&b| b == b'\n').unwrap_or(line.len());
        let mut toast = false;
        if len != 0 {
            let outcome = if (s.available)(ctx) {
                delivery.deliver(&line[..len])
            } else {
                Outcome::Failed
            };
            if matches!(outcome, Outcome::Failed) {
                stalled = true;
                break;
            }
            toast = matches!(outcome, Outcome::Toast);
            *budget -= 1;
        }
        *pos = pos.saturating_add(len).saturating_add(1);
        if toast {
            return true;
        }
    }
    if *pos >= raw.len() && !stalled {
        (s.remove)(ctx);
    } else if *pos > 0 && !(s.rewrite)(ctx, *pos) {
        s.diagnostic(ctx, DrainDiagnostic::Rewrite as u32, stalled);
    }
    s.diagnostic(ctx, DrainDiagnostic::Finished as u32, stalled);
    false
}

unsafe fn variant(files: &Files, value: View, out: Context) {
    if let Some(number) = value.value().integer() {
        (files.number)(out, number);
    } else {
        xp_json_slice_text(value, out, files.append);
    }
}

// The path is already checked. The file buffer is exclusive, including
// during in-place normalization of zero-padded book IDs.
pub(super) unsafe fn fields(input: &Inputs, ctx: Context, path: *const c_void, metadata: bool) {
    let ops = &XP_PLUGIN_OUTBOX;
    if let Some(pairs) = read_fields(
        input,
        ctx,
        path,
        metadata,
        ops.read_token,
        ops.fields,
        ops.field,
    ) {
        (ops.prefix)(pairs, metadata);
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
            let doc = View::new(value);
            let pairs = fields(ctx, metadata, xp_json_slice_count(doc));
            let (mut cursor, mut key, mut item) = (0, doc, doc);
            while xp_json_slice_pair(doc, &mut cursor, &mut key, &mut item) {
                xp_json_slice_text(key, field(pairs, true), files.append);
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
#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Transfer {
    Response,
    Download,
    Mint,
}

#[inline(never)]
pub(super) unsafe fn exchange(ctx: Context, kind: Transfer, files: &Files, minted: Context) -> i32 {
    let init = XP_PLUGIN_OUTBOX.transport;
    let mut storage = MaybeUninit::<Storage<EXCHANGE_WORDS>>::uninit();
    let ptr = storage.as_mut_ptr().cast();
    let mut ops = MaybeUninit::uninit();
    if !init(ptr, ctx, kind as u32, ops.as_mut_ptr()) {
        return -1;
    }
    let status = send(
        ops.assume_init_ref(),
        matches!(kind, Transfer::Mint),
        files,
        minted,
    );
    init(ptr, null_mut(), kind as u32, null_mut());
    status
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
        variant(files, token.assume_init(), minted);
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
