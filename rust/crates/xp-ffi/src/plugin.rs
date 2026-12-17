//! Plugin policy. Containers, JSON conversions and I/O remain synchronous leaves.
extern crate alloc;
mod legacy;
pub(crate) mod sidecar;
use crate::web_jobs::paths::{xp_plugin_path_candidate, xp_sensitive_path};
use crate::{json::Value, json_slice::View};
use alloc::{borrow::Cow, vec::Vec};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};
use xp_core::json::reader::{Error, Kind};

#[repr(u32)]
enum SubscriptionDiagnostic {
    Full,
    Long,
    Unknown,
    Added,
}
#[repr(u32)]
enum DrainDiagnostic {
    Rewrite,
    Finished,
}
#[repr(u32)]
enum ManifestField {
    TokenFile,
    TokenPath,
    ConfigFile,
    AuthType,
    AuthTokenPath,
    Toast,
    Dest,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    data: *const u8,
    len: usize,
}
impl Span {
    fn new(s: &[u8]) -> Self {
        Self {
            data: s.as_ptr(),
            len: s.len(),
        }
    }
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(self.data, self.len)
        }
    }
}
#[repr(C)]
pub struct Text {
    ctx: *mut c_void,
    view: unsafe extern "C" fn(*mut c_void) -> Span,
    replace: unsafe extern "C" fn(*mut c_void, usize, usize, Span),
}
#[repr(transparent)]
pub struct Roots([*const c_char; 3]);
// Every entry points to an immutable static C string.
unsafe impl Sync for Roots {}
#[no_mangle]
pub static xp_plugin_roots: Roots = Roots([
    c"/.crosspoint/plugins".as_ptr(),
    c"/plugins".as_ptr(),
    c"/.plugins".as_ptr(),
]);
include!(concat!(env!("OUT_DIR"), "/plugin_contract.rs"));
fn version(v: &[u8], out: &mut [u32; 3]) -> bool {
    let mut p = 0;
    for (k, slot) in out.iter_mut().enumerate() {
        if k > 0 {
            if v.get(p) != Some(&b'.') {
                return false;
            }
            p += 1;
        }
        if !v.get(p).is_some_and(u8::is_ascii_digit) {
            return false;
        }
        let mut n = 0u32;
        while let Some(&b) = v.get(p).filter(|b| b.is_ascii_digit()) {
            let Some(next) = n
                .checked_mul(10)
                .and_then(|n| n.checked_add(u32::from(b - b'0')))
            else {
                return false;
            };
            n = next;
            p += 1;
        }
        *slot = n;
    }
    p == v.len()
}
/// # Safety
/// Input spans are readable for their lengths.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_root(s: Span) -> bool {
    xp_plugin_roots
        .0
        .iter()
        .any(|&root| core::ffi::CStr::from_ptr(root).to_bytes() == s.bytes())
}
/// # Safety
/// Input spans are readable for their lengths.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_reuse_dir(dir: Span, sub: Span) -> bool {
    !sub.bytes().is_empty() && !sub.bytes().contains(&b'/') && xp_plugin_root(dir)
}
/// # Safety
/// Input spans are readable for their lengths.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_newer(c: Span, i: Span) -> bool {
    let (mut cv, mut iv) = ([0; 3], [0; 3]);
    version(c.bytes(), &mut cv) && (!version(i.bytes(), &mut iv) || cv > iv)
}
#[no_mangle]
pub extern "C" fn xp_plugin_classify(browse: bool, events: bool) -> u32 {
    if browse {
        1
    } else if events {
        2
    } else {
        0
    }
}
#[no_mangle]
pub extern "C" fn xp_plugin_picker(kind: u32, readme: bool) -> u32 {
    if kind == 1 {
        1
    } else if readme {
        2
    } else {
        0
    }
}
#[no_mangle]
pub extern "C" fn xp_plugin_discoverable(q: bool, js: bool, device: bool, manifest: bool) -> bool {
    !q && (js || device || manifest)
}
#[no_mangle]
pub extern "C" fn xp_plugin_subtitle(
    viewport: i32,
    lines: i32,
    label: i32,
    value: i32,
    subtitle: i32,
    padding: i32,
) -> i32 {
    let label = label.wrapping_mul(lines.clamp(1, 16));
    let available = viewport
        .wrapping_sub(label.max(value))
        .wrapping_sub(padding.max(0).wrapping_mul(2));
    if subtitle > 0 {
        (available / subtitle).clamp(1, 16)
    } else {
        1
    }
}
/// # Safety
/// Text callbacks must remain valid and replace must not retain spans.
/// key must not alias the string; self_value indicates that value is the whole string.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_substitute(
    t: *const Text,
    key: Span,
    value: Span,
    self_value: bool,
) {
    let t = &*t;
    let key_bytes = key.bytes();
    // An empty key cannot advance the original replacement loop.
    if key_bytes.is_empty() {
        return;
    }
    let mut pos = 0;
    loop {
        let view = (t.view)(t.ctx).bytes();
        let Some(tail) = view.get(pos..) else {
            return;
        };
        let Some(found) = tail.windows(key_bytes.len()).position(|s| s == key_bytes) else {
            return;
        };
        pos += found;
        let replacement = if self_value { (t.view)(t.ctx) } else { value };
        (t.replace)(t.ctx, pos, key.len, replacement);
        let advance = if self_value {
            (t.view)(t.ctx).len
        } else {
            value.len
        };
        let Some(next) = pos.checked_add(advance) else {
            return;
        };
        pos = next;
    }
}
/// # Safety
/// Input span is readable; append consumes borrowed spans synchronously.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_encode(
    s: Span,
    ctx: *mut c_void,
    append: unsafe extern "C" fn(*mut c_void, Span),
) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            append(ctx, Span::new(&[b]));
        } else {
            append(
                ctx,
                Span::new(&[b'%', HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]]),
            );
        }
    }
}
/// # Safety
/// Input span is readable for its length.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_relative(s: Span) -> bool {
    !s.bytes().is_empty() && s.bytes()[0] != b'/'
}
/// # Safety
/// Input span is readable for its length.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_event(s: Span) -> i32 {
    EVENTS
        .iter()
        .position(|e| &e[..e.len() - 1] == s.bytes())
        .map_or(-1, |i| i as i32)
}
#[no_mangle]
pub extern "C" fn xp_plugin_event_name(e: u32) -> *const c_char {
    EVENTS
        .get(e as usize)
        .map_or(c"".as_ptr(), |e| e.as_ptr().cast())
}
#[no_mangle]
pub extern "C" fn xp_plugin_event_mask(e: u32) -> u8 {
    1u8.checked_shl(e).unwrap_or(0)
}
/// # Safety
/// reserved points to a writable capacity value.
unsafe extern "C" fn receive(size: usize, len: usize, max: usize, reserved: *mut usize) -> bool {
    if size > max || len > max - size {
        return false;
    }
    let needed = size + len;
    if needed > *reserved {
        *reserved = max.min(needed.max((*reserved).wrapping_mul(2)));
    }
    true
}
#[repr(C)]
pub struct Response {
    body: Span,
    status: i32,
    failed: bool,
    complete: bool,
}

type SendRequest = unsafe extern "C" fn(
    *mut c_void,
    unsafe extern "C" fn(usize, usize, usize, *mut usize) -> bool,
    *mut Response,
) -> bool;

/// # Safety
/// The caller has checked cancellation. The SDK borrows receive only
/// while sending. Close frees the client and may read failure synchronously.
/// For minting, token is writable and the caller retains the response bytes
/// while using its view. The radio and diagnostics outlive the exchange.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_exchange(
    leaves: &crate::http_transfer::Leaves,
    ctx: *mut c_void,
    send: SendRequest,
    close: unsafe extern "C" fn(*mut c_void, *const Response),
    path: Span,
    token: *mut View,
) -> i32 {
    use crate::http_transfer::{
        xp_wifi_guard_enter_retire_n7_s1_s2_w3b as enter,
        xp_wifi_guard_exit_retire_n7_s1_s2_w3b as exit,
    };
    let mut response = Response {
        body: Span::new(&[]),
        status: -1,
        failed: false,
        complete: false,
    };
    let previous = enter(leaves.radio, leaves.diagnostics);
    let sent = send(ctx, receive, &mut response);
    // Complete error bodies carry OAuth polling state. Only a failed send
    // owns a partial destination that needs removing before client teardown.
    let ok = sent && !response.failed && response.status >= 0 && response.complete;
    close(
        ctx,
        if sent && !ok {
            &response
        } else {
            core::ptr::null()
        },
    );
    exit(previous, leaves.radio, leaves.diagnostics);
    if !ok {
        return -1;
    }
    let status = response.status;
    if token.is_null() {
        return status;
    }
    if !(200..300).contains(&status) {
        return -1;
    }
    let Ok(doc) = Value::parse(response.body.bytes(), xp_core::json::reader::MAX_DEPTH) else {
        return -1;
    };
    token.write(View::new(resolve(doc, path.bytes())));
    status
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Subscriber {
    name: [u8; SUB_NAME_BYTES],
    dir: [u8; SUB_DIR_BYTES],
    mask: u8,
    connect_mask: u8,
    meta_key_hash: [u32; EVENT_COUNT],
}
const EMPTY_SUB: Subscriber = Subscriber {
    name: [0; SUB_NAME_BYTES],
    dir: [0; SUB_DIR_BYTES],
    mask: 0,
    connect_mask: 0,
    meta_key_hash: [0; EVENT_COUNT],
};
fn zbytes(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
}
#[repr(C)]
pub struct Subscriptions {
    ctx: *mut c_void,
    count: unsafe extern "C" fn(*mut c_void) -> usize,
    device: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    name: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    dir: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    parse: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    event: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    options: unsafe extern "C" fn(*mut c_void, usize, *mut bool, *mut Span) -> bool,
    release: unsafe extern "C" fn(*mut c_void),
    diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, usize, usize)>,
}
/// # Safety
/// table points to eight writable subscribers. Callbacks borrow ctx synchronously;
/// name/dir spans remain valid through the current iteration.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_subscriptions(
    table: *mut [Subscriber; MAX_EVENT_PLUGINS],
    ops: *const Subscriptions,
) {
    let s = &*ops;
    let table = &mut *table;
    table.fill(EMPTY_SUB);
    let mut slot = 0;
    for i in 0..(s.count)(s.ctx) {
        if !(s.device)(s.ctx, i) {
            continue;
        }
        if slot == table.len() {
            s.diagnostic(SubscriptionDiagnostic::Full as u32, i, 0);
            break;
        }
        let name = (s.name)(s.ctx, i).bytes();
        let dir = (s.dir)(s.ctx, i).bytes();
        if name.len() >= SUB_NAME_BYTES || dir.len() >= SUB_DIR_BYTES {
            s.diagnostic(SubscriptionDiagnostic::Long as u32, i, 0);
            continue;
        }
        if !(s.parse)(s.ctx, i) {
            (s.release)(s.ctx);
            continue;
        }
        let (mut mask, mut connect) = (0, 0);
        let mut meta_key_hash = [0; EVENT_COUNT];
        let mut n = 0;
        loop {
            let event = (s.event)(s.ctx, n);
            if event.data.is_null() {
                break;
            }
            let e = xp_plugin_event(event);
            if e < 0 {
                s.diagnostic(SubscriptionDiagnostic::Unknown as u32, i, n);
            } else {
                let mut wake = false;
                let mut key = Span::new(&[]);
                if (s.options)(s.ctx, n, &mut wake, &mut key) {
                    let bit = xp_plugin_event_mask(e as u32);
                    mask |= bit;
                    if wake {
                        connect |= bit;
                    }
                    let key = key.bytes();
                    meta_key_hash[e as usize] = if key.is_empty() {
                        0
                    } else {
                        meta_key_hash_of(key)
                    };
                }
            }
            n += 1;
        }
        (s.release)(s.ctx);
        connect |= mask & xp_plugin_event_mask(Event::SleepEnter as u32);
        if mask == 0 {
            continue;
        }
        let sub = &mut table[slot];
        sub.name[..name.len()].copy_from_slice(name);
        sub.dir[..dir.len()].copy_from_slice(dir);
        sub.mask = mask;
        sub.connect_mask = connect;
        sub.meta_key_hash = meta_key_hash;
        slot += 1;
        s.diagnostic(SubscriptionDiagnostic::Added as u32, i, usize::from(mask));
    }
}
/// # Safety
/// table points to eight readable subscribers.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_any(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    e: u32,
) -> bool {
    let bit = xp_plugin_event_mask(e);
    (*table).iter().any(|s| s.name[0] != 0 && s.mask & bit != 0)
}

pub(crate) unsafe fn has_event_subscriber(table: *const [Subscriber; MAX_EVENT_PLUGINS]) -> bool {
    (0..EVENTS.len() as u32).any(|event| xp_plugin_any(table, event))
}
/// # Safety
/// table and input span are readable.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_mask(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    name: Span,
) -> u8 {
    (*table)
        .iter()
        .find(|s| s.name[0] != 0 && zbytes(&s.name) == name.bytes())
        .map_or(0, |s| s.mask)
}
#[repr(C)]
pub struct Connect {
    ctx: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *const Subscriber) -> Span,
}
/// # Safety
/// Table, operations and context remain valid for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_wants_connect(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    ops: *const Connect,
) -> bool {
    let s = &*ops;
    for sub in &*table {
        if sub.name[0] == 0 || sub.connect_mask == 0 {
            continue;
        }
        let raw = (s.read)(s.ctx, sub).bytes();
        for (i, event) in EVENTS.iter().enumerate() {
            if sub.connect_mask & (1 << i) == 0 {
                continue;
            }
            // Match the historical compact envelope, without parsing/reformatting it.
            let name = &event[..event.len() - 1];
            let needed = name.len() + 6;
            if raw.windows(needed).any(|w| {
                w.starts_with(b"\"e\":\"") && &w[5..needed - 1] == name && w[needed - 1] == b'"'
            }) {
                return true;
            }
        }
    }
    false
}
#[repr(C)]
pub struct Ops {
    ctx: *mut c_void,
    call: unsafe extern "C" fn(*mut c_void, u32, u64) -> u64,
}
impl Ops {
    unsafe fn simple(&self, op: u32) -> u64 {
        (self.call)(self.ctx, op, 0)
    }
}
#[repr(u32)]
enum AppendOp {
    Open,
    Close,
    Remove,
    Size,
    Write,
    Truncate,
    Flush,
    OpenError,
    Cap,
    Short,
}
/// # Safety
/// The operation callback borrows one outbox and serialized line synchronously.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_append(ops: *const Ops, line_size: usize) {
    let s = &*ops;
    if s.simple(AppendOp::Open as u32) == 0 {
        s.simple(AppendOp::OpenError as u32);
        return;
    }
    // The original cap used fileSize; rollback uses the full 64-bit offset.
    if s.simple(AppendOp::Size as u32) as u32 > MAX_OUTBOX_BYTES as u32 {
        s.simple(AppendOp::Close as u32);
        s.simple(AppendOp::Remove as u32);
        if s.simple(AppendOp::Open as u32) == 0 {
            return;
        }
        s.simple(AppendOp::Cap as u32);
    }
    let before = s.simple(AppendOp::Size as u32);
    if s.simple(AppendOp::Write as u32) != line_size as u64 {
        s.simple(AppendOp::Short as u32);
        (s.call)(s.ctx, AppendOp::Truncate as u32, before);
    }
    s.simple(AppendOp::Flush as u32);
}
#[repr(C)]
pub struct Drain {
    ctx: *mut c_void,
    deliver: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    remove: unsafe extern "C" fn(*mut c_void),
    rewrite: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, bool)>,
}
/// # Safety
/// raw remains readable while callbacks run, budget is exclusively writable.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_drain_lines(raw: Span, budget: *mut usize, ops: *const Drain) {
    let s = &*ops;
    let raw = raw.bytes();
    let mut pos = 0;
    let mut stalled = false;
    while pos < raw.len() && *budget > 0 {
        let line = &raw[pos..];
        let len = line.iter().position(|&b| b == b'\n').unwrap_or(line.len());
        if len != 0 {
            if !(s.deliver)(s.ctx, Span::new(&line[..len])) {
                stalled = true;
                break;
            }
            *budget -= 1;
        }
        pos = pos.saturating_add(len).saturating_add(1);
    }
    if pos >= raw.len() && !stalled {
        (s.remove)(s.ctx);
    } else if pos > 0 && !(s.rewrite)(s.ctx, pos) {
        s.diagnostic(DrainDiagnostic::Rewrite as u32, stalled);
    }
    s.diagnostic(DrainDiagnostic::Finished as u32, stalled);
}
#[repr(u32)]
enum InstallOp {
    Exists,
    RemoveBackup,
    Backup,
    Rename,
    Restore,
    RemoveTemp,
    Commit,
    RestoreError,
}
/// # Safety
/// The callback borrows one download transaction synchronously.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_install_download(status: i32, ops: *const Ops) -> i32 {
    let s = &*ops;
    if !(200..300).contains(&status) {
        s.simple(InstallOp::RemoveTemp as u32);
        return status;
    }
    s.simple(InstallOp::RemoveBackup as u32);
    let had = s.simple(InstallOp::Exists as u32) != 0;
    if had && s.simple(InstallOp::Backup as u32) == 0 {
        s.simple(InstallOp::RemoveTemp as u32);
        return -1;
    }
    if s.simple(InstallOp::Rename as u32) == 0 {
        s.simple(InstallOp::RemoveTemp as u32);
        if had && s.simple(InstallOp::Restore as u32) == 0 {
            s.simple(InstallOp::RestoreError as u32);
        }
        return -1;
    }
    s.simple(InstallOp::RemoveBackup as u32);
    s.simple(InstallOp::Commit as u32);
    status
}
#[repr(u32)]
enum DeliveryOp {
    Prepare,
    Dest,
    Download,
    Response,
    Release,
    Rejected,
    Mint,
    Metadata,
    AcceptToken,
    Toast,
}
#[repr(C)]
pub struct Delivery {
    files: *const Files,
    buffer: *mut c_void,
    token_file: *const c_void,
    token_path: Span,
    auth_type: Span,
    auth_url: Span,
    metadata_file: *mut c_void,
    dest: *const c_void,
    minted: *const c_void,
}

unsafe fn run_delivery(s: &Ops, d: &Delivery, download: bool) -> i32 {
    s.simple(DeliveryOp::Prepare as u32);
    let status = if download {
        s.simple(DeliveryOp::Dest as u32);
        if !(*d.files).allowed(d.buffer, d.dest, false) {
            s.simple(DeliveryOp::Rejected as u32);
            200 // Retrying cannot repair an unsafe manifest destination.
        } else {
            s.simple(DeliveryOp::Download as u32) as i32
        }
    } else {
        s.simple(DeliveryOp::Response as u32) as i32
    };
    s.simple(DeliveryOp::Release as u32);
    status
}
/// # Safety
/// The callback borrows one delivery, its mutable token and temporary request fields.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_deliver(
    d: &Delivery,
    download: bool,
    show_toast: bool,
    ops: *const Ops,
) -> bool {
    let s = &*ops;
    let files = &*d.files;
    if files.allowed(d.buffer, d.metadata_file, true) {
        s.simple(DeliveryOp::Metadata as u32);
    }
    (files.release)(d.metadata_file);
    let password = d.auth_type.bytes() == b"password" && d.auth_url.len != 0;
    let mut status = run_delivery(s, d, download);
    if matches!(status, 401 | 403) && password && s.simple(DeliveryOp::Mint as u32) != 0 {
        xp_plugin_save_token(
            files,
            d.buffer,
            d.token_file,
            d.token_path,
            (files.view)(d.minted),
        );
        s.simple(DeliveryOp::AcceptToken as u32);
        status = run_delivery(s, d, download);
    }
    if !(200..300).contains(&status) {
        return false;
    }
    if show_toast {
        s.simple(DeliveryOp::Toast as u32);
    }
    true
}

fn c_prefix(s: &[u8]) -> &[u8] {
    s.split(|&b| b == 0).next().unwrap_or_default()
}

fn text_or<'a>(value: Value<'a>, fallback: &'a [u8]) -> Result<Cow<'a, [u8]>, Error> {
    if value.kind == Kind::String {
        value.decoded()
    } else {
        Ok(Cow::Borrowed(fallback))
    }
}

fn resolve<'a>(mut node: Value<'a>, path: &[u8]) -> Value<'a> {
    for part in path.split(|&b| b == b'.').filter(|p| !p.is_empty()) {
        node = if part[0].is_ascii_digit() {
            let n = part
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .fold(0usize, |n, b| {
                    n.saturating_mul(10).saturating_add((b - b'0') as usize)
                });
            let index = n.min(core::ffi::c_long::MAX as usize) as i32 as usize;
            node.elements().nth(index).unwrap_or(Value {
                kind: Kind::Null,
                bytes: &[],
                legacy_strings: false,
            })
        } else {
            node.member(c_prefix(part))
        };
    }
    node
}

#[no_mangle]
pub unsafe extern "C" fn xp_plugin_resolve(view: View, path: Span) -> View {
    View::new(resolve(view.value(), path.bytes()))
}
#[repr(C)]
pub struct Request {
    ctx: *mut c_void,
    text: Option<unsafe extern "C" fn(*mut c_void, u32, Span)>,
    header: unsafe extern "C" fn(*mut c_void, Span, Span),
    reserve: unsafe extern "C" fn(*mut c_void, usize),
}
unsafe fn read_headers(obj: Value<'_>, out: &Request) -> Result<(), Error> {
    let mut count = 0;
    obj.unique_members(|_, _| {
        count += 1;
        Ok(())
    })?;
    (out.reserve)(out.ctx, count);
    obj.unique_members(|key, value| {
        let key = key.decoded()?;
        let value = text_or(value, b"")?;
        (out.header)(
            out.ctx,
            Span::new(c_prefix(&key)),
            Span::new(c_prefix(&value)),
        );
        Ok(())
    })
}

unsafe fn read_request(node: Value<'_>, default: &[u8], out: &Request) -> Result<(), Error> {
    let Some(text) = out.text else { return Ok(()) };
    for (i, key) in [b"url".as_slice(), b"method", b"body"]
        .into_iter()
        .enumerate()
    {
        let value = text_or(node.member(key), if i == 1 { default } else { b"" })?;
        text(out.ctx, i as u32, Span::new(c_prefix(&value)));
    }
    read_headers(node.member(b"headers"), out)
}

#[no_mangle]
pub unsafe extern "C" fn xp_plugin_read_request(view: View, default: Span, out: &Request) -> bool {
    read_request(view.value(), default.bytes(), out).is_ok()
}
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_read_headers(view: View, out: &Request) -> bool {
    read_headers(view.value(), out).is_ok()
}
#[repr(C)]
pub struct Locations {
    ctx: *mut c_void,
    root: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    next: unsafe extern "C" fn(*mut c_void) -> bool,
    directory: unsafe extern "C" fn(*mut c_void) -> bool,
    name: unsafe extern "C" fn(*mut c_void) -> Span,
    seen: unsafe extern "C" fn(*mut c_void) -> bool,
    claim: unsafe extern "C" fn(*mut c_void),
    path: unsafe extern "C" fn(*mut c_void, usize),
    marker: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    append: unsafe extern "C" fn(*mut c_void, bool, bool, bool),
}
/// # Safety
/// The callbacks own the current directory iterator and output containers.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_scan(ops: *const Locations, existence: bool) -> bool {
    let s = &*ops;
    for root in 0..xp_plugin_roots.0.len() {
        if !(s.root)(s.ctx, root) {
            continue;
        }
        while (s.next)(s.ctx) {
            if !(s.directory)(s.ctx) {
                continue;
            }
            let name = (s.name)(s.ctx).bytes();
            if name.is_empty() || name[0] == b'.' {
                continue;
            }
            if !existence {
                if (s.seen)(s.ctx) {
                    continue;
                }
                (s.claim)(s.ctx);
            }
            (s.path)(s.ctx, root);
            let js = (s.marker)(s.ctx, c"/plugin.js".as_ptr());
            if existence && js {
                return true;
            }
            let device = (s.marker)(s.ctx, c"/device.json".as_ptr());
            if existence && device {
                return true;
            }
            let manifest = (s.marker)(s.ctx, c"/manifest.json".as_ptr());
            if existence && manifest {
                return true;
            }
            if js || device || manifest {
                (s.append)(s.ctx, js, device, manifest);
            }
        }
    }
    false
}
#[repr(C)]
pub struct Find {
    ctx: *mut c_void,
    candidate: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    quarantined: unsafe extern "C" fn(*mut c_void) -> bool,
    clear: unsafe extern "C" fn(*mut c_void),
}
/// # Safety
/// The callbacks own one output path and borrow the requested plugin name.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_find(ops: *const Find, enabled: bool, quarantine: bool) {
    let s = &*ops;
    if enabled {
        for root in 0..xp_plugin_roots.0.len() {
            if (s.candidate)(s.ctx, root) {
                if quarantine && (s.quarantined)(s.ctx) {
                    (s.clear)(s.ctx);
                }
                return;
            }
        }
    }
    (s.clear)(s.ctx);
}
#[repr(C)]
pub struct Files {
    view: unsafe extern "C" fn(*const c_void) -> Span,
    scratch: unsafe extern "C" fn(*mut c_void, usize) -> *mut u8,
    release: unsafe extern "C" fn(*mut c_void),
    denied: unsafe extern "C" fn(*const c_void),
    append: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    number: unsafe extern "C" fn(*mut c_void, i64),
    write: unsafe extern "C" fn(*const c_void, Span) -> usize,
}
impl Files {
    unsafe fn allowed(&self, buffer: *mut c_void, file: *const c_void, manifest: bool) -> bool {
        let path = (self.view)(file);
        if path.len == 0 {
            return false;
        }
        if xp_plugin_path_candidate(path.data, path.len) {
            // The candidate uses the full string, the FAT check its C prefix.
            let len = c_prefix(path.bytes()).len();
            let scratch = (self.scratch)(buffer, len + 1);
            let denied = xp_sensitive_path(path.data, len, scratch);
            (self.release)(buffer);
            if !denied {
                return true;
            }
        }
        if manifest {
            (self.denied)(file);
        }
        false
    }
}

#[repr(C)]
pub struct Inputs {
    files: *const Files,
    buffer: *mut c_void,
    token_file: *const c_void,
    token_path: Span,
    config_file: *const c_void,
    token: *mut c_void,
}

type ReadToken = unsafe extern "C" fn(*const c_void, *mut c_void) -> Span;

/// # Safety
/// Inputs borrow disjoint native strings. The output starts empty and append
/// copies the resolved value before release invalidates the document.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_load_token(input: &Inputs, read: ReadToken) -> bool {
    let f = &*input.files;
    if !f.allowed(input.buffer, input.token_file, true) {
        return (f.view)(input.token_file).len == 0;
    }
    let raw = read(input.token_file, input.buffer);
    let ok = !raw.data.is_null()
        && legacy::parse(raw.bytes(), true).is_ok_and(|doc| {
            let value = resolve(doc, input.token_path.bytes());
            if value.kind == Kind::String {
                crate::json_slice::xp_json_slice_text(View::new(value), input.token, f.append);
            } else if let Some(number) = value.integer() {
                (f.number)(input.token, number);
            }
            (f.view)(input.token).len != 0
        });
    (f.release)(input.buffer);
    ok
}

/// # Safety
/// The file and spans outlive the call. Scratch storage is exclusive and
/// write copies the completed document before returning.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_save_token(
    f: &Files,
    buffer: *mut c_void,
    file: *const c_void,
    path: Span,
    value: Span,
) -> bool {
    if !f.allowed(buffer, file, true) {
        return false;
    }
    let mut bytes = Vec::new();
    let mut emit = |part: &[u8]| {
        if part.len() > 2048 - bytes.len() {
            return Err(());
        }
        bytes.try_reserve(part.len()).map_err(|_| ())?;
        bytes.extend_from_slice(part);
        Ok(())
    };
    if token_bytes(path.bytes(), value.bytes(), &mut emit).is_err() {
        return false;
    }
    (f.write)(file, Span::new(&bytes)) == bytes.len()
}

fn token_bytes(
    path: &[u8],
    value: &[u8],
    emit: &mut impl FnMut(&[u8]) -> Result<(), ()>,
) -> Result<(), ()> {
    use xp_core::json::write_string;
    let mut depth = 0;
    for key in path.split(|&b| b == b'.').filter(|p| !p.is_empty()) {
        emit(b"{")?;
        write_string(key, &mut *emit)?;
        emit(b":")?;
        depth += 1;
    }
    if depth == 0 {
        return Err(());
    }
    write_string(value, &mut *emit)?;
    for _ in 0..depth {
        emit(b"}")?;
    }
    Ok(())
}

#[repr(C)]
pub struct Manifest {
    ctx: *mut c_void,
    text: unsafe extern "C" fn(*mut c_void, u32, Span, bool),
    request: unsafe extern "C" fn(*mut c_void, u32, *mut Request),
    reserve: unsafe extern "C" fn(*mut c_void, usize),
    begin_handler: unsafe extern "C" fn(*mut c_void, i32),
    end_handler: unsafe extern "C" fn(*mut c_void),
}
/// The callbacks initialize a borrowed output descriptor and copy strings synchronously.
unsafe fn manifest(root: Value<'_>, s: &Manifest) -> Result<(), Error> {
    let set = |field: ManifestField, value: Value<'_>, fallback: &[u8]| -> Result<bool, Error> {
        let text = text_or(value, fallback)?;
        let text = c_prefix(&text);
        let relative = matches!(field, ManifestField::TokenFile | ManifestField::ConfigFile)
            && xp_plugin_relative(Span::new(text));
        (s.text)(s.ctx, field as u32, Span::new(text), relative);
        Ok(!text.is_empty())
    };
    let req = |field, node, default: &[u8]| {
        let mut out = MaybeUninit::uninit();
        (s.request)(s.ctx, field, out.as_mut_ptr());
        read_request(node, default, &out.assume_init())
    };
    let token = root.member(b"token");
    set(ManifestField::TokenFile, token.member(b"file"), b"")?;
    set(ManifestField::TokenPath, token.member(b"path"), b"token")?;
    set(
        ManifestField::ConfigFile,
        root.member(b"config").member(b"file"),
        b"",
    )?;
    let auth = root.member(b"auth");
    set(
        ManifestField::AuthType,
        auth.member(b"type"),
        b"device_code",
    )?;
    req(0, auth.member(b"request"), b"POST")?;
    set(
        ManifestField::AuthTokenPath,
        auth.member(b"token_path"),
        b"access_token",
    )?;
    (s.reserve)(s.ctx, 2);
    root.member(b"events").unique_members(|key, event| {
        let key = key.decoded()?;
        let id = xp_plugin_event(Span::new(c_prefix(&key)));
        if id < 0 {
            return Ok(());
        }
        (s.begin_handler)(s.ctx, id);
        let dl = event.member(b"download");
        let node = if dl.member(b"url").kind == Kind::String {
            req(1, dl, b"GET")?;
            if !set(ManifestField::Dest, dl.member(b"dest"), b"")? {
                return Ok(());
            }
            dl
        } else {
            let req_node = event.member(b"request");
            req(1, req_node, b"POST")?;
            req_node
        };
        set(ManifestField::Toast, event.member(b"toast"), b"")?;
        if !c_prefix(&text_or(node.member(b"url"), b"")?).is_empty() {
            (s.end_handler)(s.ctx)
        }
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_manifest(view: View, ops: &Manifest) -> bool {
    manifest(view.value(), ops).is_ok()
}
#[repr(C)]
pub struct Var {
    pub(crate) key: *const c_char,
    pub(crate) value: *const c_char,
}
#[repr(C)]
pub struct Sequence {
    sequence: u32,
}
#[repr(C)]
pub struct Emit {
    pub(crate) ctx: *mut c_void,
    pub(crate) random: unsafe extern "C" fn(*mut c_void) -> u32,
    pub(crate) time: unsafe extern "C" fn(*mut c_void) -> i64,
    pub(crate) bytes: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    pub(crate) append: unsafe extern "C" fn(*mut c_void, *const Subscriber, usize),
    pub(crate) oversize: unsafe extern "C" fn(*mut c_void, usize),
}
fn meta_key_hash_of(key: &[u8]) -> u32 {
    let hash = key.iter().fold(2166136261u32, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    if hash == 0 {
        1
    } else {
        hash
    }
}

#[repr(C, align(8))]
struct MetadataStorage {
    words: [MaybeUninit<usize>; 30],
}

#[repr(C)]
struct Buffer {
    data: *mut u8,
    len: usize,
}

extern "C" {
    // A null path drops the document created by a successful read.
    fn xp_native_plugin_metadata(
        storage: *mut MetadataStorage,
        path: *const c_char,
        bytes: *mut Buffer,
    ) -> bool;
}

#[inline(never)]
unsafe fn metadata_mask(table: &[Subscriber; MAX_EVENT_PLUGINS], event: usize, book: &[u8]) -> u8 {
    if book.is_empty() {
        return 0;
    }

    let suffix = b".meta.json";
    let len = book.len() + suffix.len();
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(2 * (len + 1)).is_err() {
        return 0;
    }
    bytes.extend_from_slice(book);
    bytes.extend_from_slice(suffix);
    bytes.resize(2 * (len + 1), 0);
    let (path, scratch) = bytes.split_at_mut(len + 1);
    if !xp_plugin_path_candidate(path.as_ptr(), len)
        || xp_sensitive_path(path.as_ptr(), len, scratch.as_mut_ptr())
    {
        return 0;
    }

    let mut storage = MetadataStorage {
        words: [MaybeUninit::uninit(); 30],
    };
    let mut contents = MaybeUninit::uninit();
    if !xp_native_plugin_metadata(&mut storage, path.as_ptr().cast(), contents.as_mut_ptr()) {
        return 0;
    }
    drop(bytes);
    let contents: Buffer = contents.assume_init();
    let raw = core::slice::from_raw_parts_mut(contents.data, contents.len);
    let mut matches = 0;
    if let Ok(root) = sidecar::parse(raw) {
        let result = root.unique_members(|key, value| {
            let nonempty = value.kind == xp_core::json::reader::Kind::String
                && !value
                    .decoded()?
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or_default()
                    .is_empty();
            if nonempty || value.integer().is_some() {
                let key = key.decoded()?;
                let hash = meta_key_hash_of(key.split(|&b| b == 0).next().unwrap_or_default());
                for (i, sub) in table.iter().enumerate() {
                    if sub.meta_key_hash[event] == hash {
                        matches |= 1 << i;
                    }
                }
            }
            Ok(())
        });
        if result.is_err() {
            matches = 0;
        }
    }
    xp_native_plugin_metadata(&mut storage, core::ptr::null(), core::ptr::null_mut());
    matches
}

/// # Safety
/// Table has eight entries, sequence is exclusively writable, vars has count entries.
/// Text callbacks copy values; the boolean marks static envelope keys.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_emit(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    sequence: *mut Sequence,
    event: u32,
    vars: *const Var,
    count: usize,
    ops: *const Emit,
) {
    if event as usize >= EVENT_COUNT || !xp_plugin_any(table, event) {
        return;
    }
    let s = &*ops;
    let seq = &mut *sequence;
    let nonce = (s.random)(s.ctx);
    seq.sequence = seq.sequence.wrapping_add(1);
    let mut id = [0u8; 24];
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (i, b) in id[..8].iter_mut().enumerate() {
        *b = HEX[((nonce >> ((7 - i) * 4)) & 15) as usize];
    }
    id[8] = b'-';
    let mut digits = [0u8; 10];
    let mut n = seq.sequence;
    let mut used = 0;
    loop {
        digits[used] = b'0' + (n % 10) as u8;
        used += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    for i in 0..used {
        id[9 + i] = digits[used - 1 - i];
    }
    let mut len = 0usize;
    let mut saved = true;
    let mut write = |p: &[u8]| {
        len = len.saturating_add(p.len());
        if saved && len <= MAX_EVENT_LINE {
            saved = (s.bytes)(s.ctx, Span::new(p));
        }
        Ok::<_, core::convert::Infallible>(())
    };
    use xp_core::json::{number, write_string};
    write(b"{\"e\":").unwrap();
    write_string(
        CStr::from_ptr(xp_plugin_event_name(event)).to_bytes(),
        &mut write,
    )
    .unwrap();
    write(b",\"id\":").unwrap();
    write_string(&id[..9 + used], &mut write).unwrap();
    write(b",\"ts\":").unwrap();
    let timestamp = (s.time)(s.ctx);
    if timestamp < 0 {
        write(b"-").unwrap();
    }
    let mut decimal = [0; 32];
    write(number::integer(timestamp.unsigned_abs(), &mut decimal)).unwrap();
    write(b",\"vars\":{").unwrap();
    let vars = if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(vars, count)
    };
    let mut first = true;
    let mut book: &[u8] = b"";
    let mut path: &[u8] = b"";
    for (i, var) in vars.iter().enumerate() {
        if var.key.is_null() {
            continue;
        }
        let key = CStr::from_ptr(var.key);
        if key.to_bytes().len() > xp_core::json::reader::MAX_RETAINED_STRING_BYTES {
            continue;
        }
        if vars[..i]
            .iter()
            .any(|v| !v.key.is_null() && CStr::from_ptr(v.key) == key)
        {
            continue;
        }
        let last = vars[i..]
            .iter()
            .rev()
            .find(|v| !v.key.is_null() && CStr::from_ptr(v.key) == key)
            .unwrap();
        if !first {
            write(b",").unwrap();
        }
        first = false;
        write_string(key.to_bytes(), &mut write).unwrap();
        write(b":").unwrap();
        if last.value.is_null() {
            write(b"null").unwrap();
        } else {
            let text = CStr::from_ptr(last.value).to_bytes();
            if text.len() > xp_core::json::reader::MAX_RETAINED_STRING_BYTES {
                write(b"null").unwrap();
                continue;
            }
            write_string(text, &mut write).unwrap();
            match key.to_bytes() {
                b"book" => book = text,
                b"path" => path = text,
                _ => {}
            }
        }
    }
    write(b"}}\n").unwrap();
    let book = if book.is_empty() { path } else { book };
    if len > MAX_EVENT_LINE {
        (s.oversize)(s.ctx, len);
        return;
    }
    if !saved {
        return;
    }
    let bit = xp_plugin_event_mask(event);
    let mut metadata_matches = None;
    for (index, sub) in (*table).iter().enumerate() {
        if sub.name[0] == 0 || sub.mask & bit == 0 {
            continue;
        }
        if sub.meta_key_hash[event as usize] != 0 {
            let matches = *metadata_matches
                .get_or_insert_with(|| metadata_mask(&*table, event as usize, book));
            if matches & (1 << index) == 0 {
                continue;
            }
        }
        (s.append)(s.ctx, sub, len);
    }
}
#[repr(C)]
pub struct Substitution {
    ctx: *mut c_void,
    pair: unsafe extern "C" fn(*mut c_void, u32, usize, *mut Span, *mut Span) -> bool,
    replace: unsafe extern "C" fn(*mut c_void, Span, Span, bool),
}
/// # Safety
/// Input spans and callbacks remain valid for this synchronous template expansion.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_event_substitute(
    token: Span,
    ts: Span,
    id: Span,
    ops: *const Substitution,
) {
    let s = &*ops;
    (s.replace)(s.ctx, Span::new(b"{token}"), token, false);
    let (mut key, mut value) = (Span::new(&[]), Span::new(&[]));
    for group in 0..2 {
        let mut i = 0;
        while (s.pair)(s.ctx, group, i, &mut key, &mut value) {
            (s.replace)(s.ctx, key, value, false);
            i += 1;
        }
    }
    (s.replace)(s.ctx, Span::new(b"{event.ts}"), ts, false);
    (s.replace)(s.ctx, Span::new(b"{event.id}"), id, false);
    let mut i = 0;
    while (s.pair)(s.ctx, 2, i, &mut key, &mut value) {
        (s.replace)(s.ctx, key, value, true);
        i += 1;
    }
}
#[repr(C)]
pub struct DrainFile {
    ctx: *mut c_void,
    exists: unsafe extern "C" fn(*mut c_void) -> bool,
    read: unsafe extern "C" fn(*mut c_void) -> bool,
    manifest: unsafe extern "C" fn(*mut c_void) -> bool,
    handlers: unsafe extern "C" fn(*mut c_void) -> usize,
    remove: unsafe extern "C" fn(*mut c_void),
    inputs: unsafe extern "C" fn(*mut c_void, *mut Inputs),
    config: unsafe extern "C" fn(*mut c_void),
    lines: unsafe extern "C" fn(*mut c_void, *mut usize),
}
/// # Safety
/// Callbacks borrow one outbox, manifest and token; budget is exclusively writable.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_drain_file(
    budget: *mut usize,
    ops: *const DrainFile,
    read: ReadToken,
) {
    let s = &*ops;
    if !(s.exists)(s.ctx) || !(s.read)(s.ctx) || !(s.manifest)(s.ctx) {
        return;
    }
    if (s.handlers)(s.ctx) == 0 {
        (s.remove)(s.ctx);
        return;
    }
    let mut input = MaybeUninit::uninit();
    (s.inputs)(s.ctx, input.as_mut_ptr());
    let input = input.assume_init();
    xp_plugin_load_token(&input, read);
    if (*input.files).allowed(input.buffer, input.config_file, true) {
        (s.config)(s.ctx);
    }
    (s.lines)(s.ctx, budget);
}
/// # Safety
/// The table is readable and drain consumes one subscriber synchronously.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_drain_all(
    table: *const [Subscriber; MAX_EVENT_PLUGINS],
    mut budget: usize,
    ctx: *mut c_void,
    drain: unsafe extern "C" fn(*mut c_void, *const Subscriber, *mut usize),
) {
    for sub in &*table {
        if budget == 0 {
            break;
        }
        if sub.name[0] != 0 {
            drain(ctx, sub, &mut budget);
        }
    }
}
/// # Safety
/// event_at accepts indices below count. usize::MAX means the line is discarded.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_pick_handler(
    parsed: bool,
    event: i32,
    count: usize,
    ctx: *mut c_void,
    event_at: unsafe extern "C" fn(*mut c_void, usize) -> i32,
) -> usize {
    if !parsed {
        return usize::MAX;
    }
    (0..count)
        .find(|&i| event_at(ctx, i) == event)
        .unwrap_or(usize::MAX)
}
impl Subscriptions {
    unsafe fn diagnostic(&self, event: u32, index: usize, value: usize) {
        if let Some(callback) = self.diagnostic {
            callback(self.ctx, event, index, value);
        }
    }
}

impl Drain {
    unsafe fn diagnostic(&self, event: u32, stalled: bool) {
        if let Some(callback) = self.diagnostic {
            callback(self.ctx, event, stalled);
        }
    }
}
