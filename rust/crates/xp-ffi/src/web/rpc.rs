//! Relay/crypto validation and response policy over synchronous platform leaves.
#[cfg(not(crust_shipping))]
use super::Services;
use super::{c_bytes, component, Output, Request, Span};
use crate::json::Value;
#[cfg(not(crust_shipping))]
use core::ffi::c_char;
use core::ffi::{c_void, CStr};
use xp_core::json::reader::{Error, Kind};
use xp_core::web_wire::{self as wire, response};

#[cfg(not(crust_shipping))]
#[repr(C)]
pub struct Rpc {
    #[cfg(not(crust_shipping))]
    pub(super) files: *const Services,
    pub(super) send: unsafe extern "C" fn(*mut c_void, u16, *const c_char),
    pub(super) release: unsafe extern "C" fn(*mut c_void, bool),
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Header {
    pub(super) name: Span,
    pub(super) value: Span,
}
#[cfg(not(crust_shipping))]
#[path = "../../../../../test/web_server/net_freeze/exchange/relay.rs"]
mod host;
#[cfg(not(crust_shipping))]
pub(super) use host::Relay;
#[cfg(crust_shipping)]
pub(super) struct Relay;

#[repr(C)]
pub(super) struct RelayHead {
    status: i32,
    length: i32,
    headers: *const c_void,
    count: usize,
    minor: u8,
}
pub(super) type Push = unsafe extern "C" fn(*mut RelaySink, *const RelayHead, Span) -> bool;
enum Phase {
    Waiting,
    Rejected,
    Body { chunked: bool, remaining: usize },
    Failed,
}
pub(super) struct RelaySink {
    ctx: *mut c_void,
    relay: *const Relay,
    phase: Phase,
}
pub(super) struct RpcRequest<'a, 's> {
    pub(super) r: Request<'a, 's>,
    #[cfg(not(crust_shipping))]
    pub(super) s: &'a Rpc,
}
impl RpcRequest<'_, '_> {
    pub(super) fn begin(&self) -> Option<Value<'_>> {
        if self.r.flags() & 32 == 0 {
            self.r.send(403, b"plugin system disabled");
            return None;
        }
        let body = self.r.argument(c"plain");
        if body.data.is_null() {
            self.send(400, c"{\"error\":\"missing body\"}");
            return None;
        }
        let root = Value::parse(unsafe { body.bytes() }, xp_core::json::reader::MAX_DEPTH).ok();
        if root.is_none() {
            self.send(400, c"{\"error\":\"bad json\"}");
        }
        root
    }
    pub(super) fn headers(
        &self,
        root: Value<'_>,
        sink: unsafe extern "C" fn(*mut c_void, Header),
    ) -> bool {
        root.member(b"headers")
            .unique_members(|k, v| {
                let name = k.decoded()?;
                let value = v.string_or_empty().map_err(|_| Error::Sink)?;
                unsafe {
                    sink(
                        self.r.ptr(),
                        Header {
                            name: Span::new(c_bytes(&name)),
                            value: Span::new(c_bytes(&value)),
                        },
                    )
                };
                Ok(())
            })
            .is_ok()
    }
    pub(super) fn send(&self, code: u16, body: &CStr) {
        #[cfg(crust_shipping)]
        self.r
            .response(code, c"application/json", Some(body.to_bytes()));
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.send)(self.r.ptr(), code, body.as_ptr())
        }
    }
    pub(super) fn release(&mut self, arguments: bool) {
        #[cfg(crust_shipping)]
        self.r.release_rpc(arguments);
        #[cfg(not(crust_shipping))]
        unsafe {
            (self.s.release)(self.r.ptr(), arguments)
        }
    }
}
/// # Safety
/// The descriptor and its context remain valid for the call. Callbacks cannot reenter.
#[inline(never)]
pub(super) unsafe fn relay(
    ctx: super::Entry<'_, '_>,
    #[cfg(not(crust_shipping))] rpc: &Rpc,
    s: &Relay,
) {
    #[cfg(not(crust_shipping))]
    let Some(files) = (unsafe { rpc.files.as_ref() }) else {
        return;
    };
    let mut r = RpcRequest {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services: files,
        },
        #[cfg(not(crust_shipping))]
        s: rpc,
    };
    let ctx = r.r.ptr();
    {
        let Some(root) = r.begin() else {
            return;
        };
        let [Ok(plugin), Ok(url), Ok(method), Ok(body)] =
            [b"plugin".as_slice(), b"url", b"method", b"body"]
                .map(|k| root.member(k).string_or_empty())
        else {
            r.send(503, c"{\"error\":\"out of memory\"}");
            return;
        };
        if !component(c_bytes(&plugin)) || c_bytes(&url).is_empty() {
            r.send(400, c"{\"error\":\"missing plugin/url\"}");
            return;
        }
        if !r.headers(root, s.request_header()) {
            r.send(503, c"{\"error\":\"out of memory\"}");
            return;
        }
        let method = if root.member(b"method").kind == Kind::String {
            c_bytes(&method)
        } else {
            b"GET"
        };
        unsafe {
            s.prepare(
                ctx,
                Span::new(c_bytes(&url)),
                Span::new(method),
                Span::new(c_bytes(&body)),
            );
        }
    }
    r.release(true);
    unsafe {
        s.suspend(ctx, true);
    }
    let mut sink = RelaySink {
        ctx,
        relay: s,
        phase: Phase::Waiting,
    };
    let complete = unsafe { s.stream(ctx, &mut sink) };
    match sink.phase {
        Phase::Waiting | Phase::Rejected => r.send(
            502,
            cr#"{"error":"relay failed; large bodies need /api/fetch"}"#,
        ),
        Phase::Body { chunked: true, .. } if complete => {
            let _ = response::block(&mut sink, true, &[]);
        }
        _ => {}
    }
    unsafe {
        s.suspend(ctx, false);
    }
}

impl wire::Output for RelaySink {
    fn write(&mut self, bytes: &[u8]) -> wire::Result<()> {
        if unsafe { (*self.relay).write(self.ctx, Span::new(bytes)) } {
            Ok(())
        } else {
            self.phase = Phase::Failed;
            Err(wire::Error::Stalled)
        }
    }
}

// Build only the head before its single socket write. This keeps OOM before
// the first byte recoverable and never accumulates the upstream body.
struct HeadBuffer(super::Text);
impl wire::Output for HeadBuffer {
    fn write(&mut self, bytes: &[u8]) -> wire::Result<()> {
        self.0.append(bytes).map_err(|_| wire::Error::Limit)
    }
}

const BODY_LIMIT: usize = 64 * 1024;
impl RelaySink {
    fn start(&mut self, head: &RelayHead) -> super::Result<()> {
        use wire::Output;
        let length = usize::try_from(head.length).ok();
        if length.is_some_and(|n| n > BODY_LIMIT) || head.status < 0 {
            return Err(());
        }
        let mut headers = super::Text::new(b"[")?;
        for index in 0..head.count {
            let h = unsafe { (*self.relay).header(head.headers, index) };
            headers.append(if index == 0 { b"[" } else { b",[" })?;
            headers.quoted(unsafe { h.name.bytes() })?;
            headers.append(b",")?;
            headers.quoted(unsafe { h.value.bytes() })?;
            headers.append(b"]")?;
        }
        headers.append(b"]")?;
        let mut status = [0; 10];
        let mut pos = status.len();
        let mut value = head.status as u32;
        loop {
            pos -= 1;
            status[pos] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        let mut out = HeadBuffer(super::Text::new(b"")?);
        response::Writer::start(
            &mut out,
            head.minor,
            200,
            b"application/octet-stream",
            &[
                (b"X-Relay-Status", &status[pos..]),
                (b"X-Relay-Headers", headers.bytes()),
            ],
            length,
        )
        .map_err(|_| ())?;
        self.write(out.0.bytes()).map_err(|_| ())?;
        self.phase = Phase::Body {
            chunked: head.minor != 0 && length.is_none(),
            remaining: BODY_LIMIT,
        };
        Ok(())
    }
}

// SAFETY: request_tls lends the stack sink exclusively for this call.
// The header list and body spans expire before control returns to TLS.
#[inline(never)]
pub(super) unsafe extern "C" fn relay_push(
    sink: *mut RelaySink,
    head: *const RelayHead,
    data: Span,
) -> bool {
    let sink = unsafe { &mut *sink };
    match (&mut sink.phase, unsafe { head.as_ref() }) {
        (Phase::Waiting, Some(head)) if data.len == 0 => {
            sink.phase = Phase::Rejected;
            sink.start(head).is_ok()
        }
        (Phase::Body { chunked, remaining }, None) if data.len <= *remaining => {
            *remaining -= data.len;
            let chunked = *chunked;
            data.len == 0 || response::block(sink, chunked, unsafe { data.bytes() }).is_ok()
        }
        _ => {
            sink.phase = Phase::Failed;
            false
        }
    }
}

// The historical C++ server in test/web_wire still supplies the NETD table.
#[cfg(feature = "app-test")]
#[path = "../../../../test/web_crypto_legacy.rs"]
mod legacy;

// SAFETY: All calls below are synchronous. SDK output spans are borrowed
// until the next encoding or clear. The four loans use matching new[]/delete[].
unsafe extern "C" {
    fn xp_web_crypto_new() -> *mut c_void;
    fn xp_web_crypto_delete(owner: *mut c_void);
    fn xp_web_crypto_init(owner: *mut c_void);
    fn xp_web_bytes_new(n: usize) -> *mut u8;
    fn xp_web_bytes_delete(p: *mut u8);
    pub(super) fn xp_web_decode(text: Span, out: *mut u8, capacity: usize) -> i32;
    fn xp_web_random(owner: *mut c_void, out: *mut u8, len: usize);
    fn xp_web_hash(owner: *mut c_void, sha1: bool, bytes: Span, out: *mut u8);
    fn xp_web_encrypt(key: Span, iv: Span, out: *mut u8, len: usize) -> i32;
    fn xp_web_decrypt(owner: *mut c_void, key: Span, iv: Span, data: Span, out: *mut u8) -> bool;
    fn xp_web_private(owner: *mut c_void, key: Span, data: Span, out: *mut u8) -> isize;
    fn xp_web_public(owner: *mut c_void, key: Span, data: Span, out: *mut u8) -> isize;
    fn xp_web_generate(owner: *mut c_void) -> bool;
    fn xp_web_sign(owner: *mut c_void, key: Span, hash: Span, out: *mut u8) -> bool;
    fn xp_web_extract(owner: *mut c_void, data: Span) -> bool;
    fn xp_web_crypto_output(owner: *mut c_void, index: u32) -> Span;
    fn xp_web_crypto_error(owner: *mut c_void) -> Span;
    fn xp_web_crypto_password(owner: *mut c_void, text: Span);
    fn xp_web_crypto_encode(owner: *mut c_void, bytes: Span, out: *mut Span) -> bool;
    fn xp_web_crypto_clear(owner: *mut c_void);
    #[cfg(not(crust_shipping))]
    fn xp_web_crypto_oom(p: *mut c_void, operation: *const c_char);
}

use core::ptr::NonNull;

#[derive(Default)]
struct Loans([Option<NonNull<u8>>; 4]);
impl Loans {
    fn replace(&mut self, slot: usize, len: usize) -> *mut u8 {
        // SAFETY: Replacement is fallible even for zero bytes. A refusal
        // consumes the previous loan too, just like unique_ptr assignment.
        unsafe {
            let bytes = xp_web_bytes_new(len);
            if let Some(old) = core::mem::replace(&mut self.0[slot], NonNull::new(bytes)) {
                xp_web_bytes_delete(old.as_ptr());
            }
            bytes
        }
    }
    fn release(&mut self, reverse: bool) {
        for i in 0..4 {
            if let Some(bytes) = self.0[if reverse { 3 - i } else { i }].take() {
                // SAFETY: Taking a slot transfers its only live allocation.
                unsafe { xp_web_bytes_delete(bytes.as_ptr()) }
            }
        }
    }
}
impl Drop for Loans {
    fn drop(&mut self) {
        // On an execution failure the 503 precedes reverse destruction.
        self.release(true);
    }
}

const EMPTY: Span = Span {
    data: b"".as_ptr(),
    len: 0,
};
struct CryptoRequest<'a, 's> {
    r: RpcRequest<'a, 's>,
    sdk: NonNull<c_void>,
    loans: Loans,
    encode_failed: bool,
    output: super::json_output::Object,
}
type CryptoResult = core::result::Result<(), &'static CStr>;
impl CryptoRequest<'_, '_> {
    fn oom(&self, reason: &CStr) {
        #[cfg(crust_shipping)]
        {
            crate::net_log::crypto(reason);
        }
        #[cfg(not(crust_shipping))]
        unsafe {
            xp_web_crypto_oom(self.r.r.ptr(), reason.as_ptr());
        }
        self.r.send(503, c"{\"error\":\"out of memory\"}");
    }

    fn decode(&mut self, root: Value, field: &CStr, slot: usize, oom: &mut bool) -> Span {
        let Ok(bytes) = root.member(field.to_bytes()).string_or_empty() else {
            *oom = true;
            return EMPTY;
        };
        let bytes = c_bytes(&bytes);
        if bytes.is_empty() || bytes.len() > 64 * 1024 {
            return EMPTY;
        }
        let capacity = bytes.len() * 3 / 4 + 3;
        let data = self.loans.replace(slot, capacity);
        if data.is_null() {
            *oom = true;
            return EMPTY;
        }
        let n = unsafe { xp_web_decode(Span::new(bytes), data, capacity) };
        Span {
            data,
            len: if n < 0 { 0 } else { n as usize },
        }
    }
    fn allocate(
        &mut self,
        size: usize,
        reason: &'static CStr,
    ) -> core::result::Result<*mut u8, &'static CStr> {
        let data = self.loans.replace(3, size);
        if data.is_null() && size != 0 {
            Err(reason)
        } else {
            Ok(data)
        }
    }
    fn encoded(&mut self, key: &CStr, bytes: Span) {
        let mut encoded = EMPTY;
        self.encode_failed |=
            !unsafe { xp_web_crypto_encode(self.sdk.as_ptr(), bytes, &mut encoded) }
                || self
                    .output
                    .text(key.to_bytes(), unsafe { encoded.bytes() })
                    .is_err();
    }
    fn error(&mut self, text: &CStr) {
        self.encode_failed |= self.output.text(b"error", text.to_bytes()).is_err();
    }
    fn detail(&mut self, prefix: &[u8], suffix: &[u8]) {
        let detail = unsafe { xp_web_crypto_error(self.sdk.as_ptr()).bytes() };
        self.encode_failed |= self
            .output
            .parts(b"error", &[prefix, detail, suffix])
            .is_err();
    }
    fn outputs(&mut self, first: &CStr, second: &CStr) {
        for (i, key) in [first, second].iter().enumerate() {
            self.encoded(key, unsafe {
                xp_web_crypto_output(self.sdk.as_ptr(), i as u32)
            });
        }
    }
    #[inline(never)]
    fn execute(&mut self, root: Value) -> CryptoResult {
        let op = root.member(b"op").string_or_empty().map_err(|_| c"input")?;
        let op = c_bytes(&op);
        let mut oom = false;
        match op {
            b"random" => {
                let n = {
                    root.member(b"len")
                        .integer()
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(16)
                }
                .clamp(0, 4096) as usize;
                let out = self.allocate(n, c"random output")?;
                if n != 0 {
                    unsafe { xp_web_random(self.sdk.as_ptr(), out, n) };
                }
                self.encoded(c"data", Span { data: out, len: n });
            }
            b"sha1" | b"sha256" => {
                let n = if op == b"sha1" { 20 } else { 32 };
                let data = self.decode(root, c"data", 0, &mut oom);
                if oom {
                    return Err(c"input");
                }
                let mut hash = [0; 32];
                unsafe { xp_web_hash(self.sdk.as_ptr(), n == 20, data, hash.as_mut_ptr()) };
                self.encoded(c"data", Span::new(&hash[..n]));
            }
            b"aesenc" | b"aesdec" => {
                let encrypt = op == b"aesenc";
                let key = self.decode(root, c"key", 0, &mut oom);
                let iv = self.decode(root, c"iv", 1, &mut oom);
                let data = self.decode(root, c"data", 2, &mut oom);
                if oom {
                    return Err(c"input");
                }
                if key.len != 16 || iv.len != 16 {
                    self.error(c"key/iv must be 16 bytes");
                } else if encrypt {
                    let n = (data.len / 16 + 1) * 16;
                    // Both allocations are attempted before checking either, as in C++.
                    let out = self.loans.replace(3, n);
                    if !out.is_null() {
                        unsafe {
                            core::ptr::copy_nonoverlapping(data.data, out, data.len);
                            core::ptr::write_bytes(
                                out.add(data.len),
                                (n - data.len) as u8,
                                n - data.len,
                            );
                        }
                    }
                    let result = unsafe { xp_web_encrypt(key, iv, out, n) };
                    if result == -2 {
                        return Err(c"AES output");
                    }
                    if result >= 0 {
                        self.encoded(c"data", Span { data: out, len: n });
                    } else {
                        self.error(c"aesenc failed");
                    }
                } else if !data.len.is_multiple_of(16) {
                    self.error(c"data not block-aligned");
                } else {
                    let out = self.allocate(data.len, c"AES output")?;
                    let mut empty = 0;
                    let out = if data.len == 0 { &mut empty } else { out };
                    if unsafe { xp_web_decrypt(self.sdk.as_ptr(), key, iv, data, out) } {
                        self.encoded(
                            c"data",
                            Span {
                                data: out,
                                len: data.len,
                            },
                        );
                    } else {
                        self.error(c"aesdec failed");
                    }
                }
            }
            b"rsadec" | b"pubencrypt" => {
                let private = op == b"rsadec";
                let key = self.decode(
                    root,
                    if private { c"private" } else { c"cert" },
                    0,
                    &mut oom,
                );
                let data = self.decode(root, c"data", 1, &mut oom);
                if oom {
                    return Err(c"input");
                }
                let out = self.allocate(512, c"RSA output")?;
                // SAFETY: Both primitives use a 512-byte output loan.
                let n = unsafe {
                    if private {
                        xp_web_private(self.sdk.as_ptr(), key, data, out)
                    } else {
                        xp_web_public(self.sdk.as_ptr(), key, data, out)
                    }
                };
                if n > 0 || (!private && n == 0) {
                    self.encoded(
                        c"data",
                        Span {
                            data: out,
                            len: n as usize,
                        },
                    );
                } else if private {
                    self.error(c"rsadec failed");
                } else {
                    let mut bytes = [0; 64];
                    let mut suffix = Output::new(&mut bytes);
                    suffix.add(b" (cert ");
                    suffix.number(key.len);
                    suffix.add(b"B, data ");
                    suffix.number(data.len);
                    suffix.add(b"B)");
                    self.detail(b"pubencrypt failed: ", suffix.bytes());
                }
            }
            b"keygen" => {
                if unsafe { xp_web_generate(self.sdk.as_ptr()) } {
                    self.outputs(c"public", c"private");
                } else {
                    self.detail(b"keygen failed: ", b"");
                }
            }
            b"sign" => {
                let key = self.decode(root, c"private", 0, &mut oom);
                let hash = self.decode(root, c"hash", 1, &mut oom);
                if oom {
                    return Err(c"input");
                }
                if hash.len != 20 {
                    self.error(c"hash must be 20 bytes");
                } else {
                    self.sign(key, hash);
                }
            }
            b"pkcs12" => {
                let data = self.decode(root, c"data", 0, &mut oom);
                if oom {
                    return Err(c"input");
                }
                unsafe {
                    let password = root
                        .member(b"password")
                        .string_or_empty()
                        .map_err(|_| c"input")?;
                    xp_web_crypto_password(self.sdk.as_ptr(), Span::new(c_bytes(&password)));
                    self.r.release(false);
                }
                if data.len == 0 {
                    self.error(c"pkcs12 failed: bundle missing, invalid, or out of memory");
                } else if unsafe { xp_web_extract(self.sdk.as_ptr(), data) } {
                    self.outputs(c"key", c"cert");
                } else {
                    self.detail(b"pkcs12 failed: ", b"");
                }
            }
            _ => self.error(c"unknown op"),
        }
        Ok(())
    }
    #[inline(never)]
    fn sign(&mut self, key: Span, hash: Span) {
        let mut signature = [0; 128];
        // SAFETY: execute validated the 20-byte hash. The SDK writes 128 bytes.
        if unsafe { xp_web_sign(self.sdk.as_ptr(), key, hash, signature.as_mut_ptr()) } {
            self.encoded(c"data", Span::new(&signature));
        } else {
            self.error(c"sign failed");
        }
    }
}
/// # Safety
/// The session and RPC services are exclusively borrowed through the final send.
pub(super) unsafe fn crypto(
    ctx: super::Entry<'_, '_>,
    #[cfg(not(crust_shipping))] rpc: &Rpc,
) -> super::Result<()> {
    let sdk = NonNull::new(xp_web_crypto_new()).ok_or(())?;
    #[cfg(not(crust_shipping))]
    let files = &*rpc.files;
    let r = RpcRequest {
        r: Request {
            ctx,
            #[cfg(not(crust_shipping))]
            services: files,
        },
        #[cfg(not(crust_shipping))]
        s: rpc,
    };
    if let Some(root) = r.begin() {
        xp_web_crypto_init(sdk.as_ptr());
        let mut c = CryptoRequest {
            r: RpcRequest {
                r: r.r,
                #[cfg(not(crust_shipping))]
                s: rpc,
            },
            sdk,
            loans: Loans::default(),
            encode_failed: false,
            output: super::json_output::Object::default(),
        };
        match c.execute(root) {
            Err(reason) => c.oom(reason),
            Ok(()) => {
                c.loans.release(false);
                xp_web_crypto_clear(sdk.as_ptr());
                let result = if c.encode_failed {
                    Err(())
                } else {
                    c.output.finish()
                };
                if let Ok(bytes) = result {
                    r.r.response(200, c"application/json", Some(bytes));
                } else {
                    c.oom(c"response");
                }
            }
        }
    }
    xp_web_crypto_delete(sdk.as_ptr());
    Ok(())
}
