//! Endpoint policy over the SDK resumable transport; no downloader or retained state.
use super::rpc::{Header, Rpc, RpcRequest};
use super::{Io, Request, Services, Span};
use core::ffi::{c_char, c_void, CStr};
use xp_core::json::reader::Kind;

#[repr(C)]
pub struct Result {
    status: i32,
    total: usize,
    complete: bool,
    error_body: Span,
}
#[repr(C)]
pub struct Sink {
    write: unsafe extern "C" fn(*mut c_void, Span) -> bool,
    rewind: unsafe extern "C" fn(*mut c_void) -> bool,
    poll: unsafe extern "C" fn(*mut c_void) -> bool,
    configure: unsafe extern "C" fn(*mut c_void, *mut c_void, bool),
}
#[repr(C)]
pub struct Fetch {
    pub(super) request: *const Rpc,
    pub(super) prepare: unsafe extern "C" fn(*mut c_void, u32, Span),
    pub(super) request_header: unsafe extern "C" fn(*mut c_void, Header),
    pub(super) path: unsafe extern "C" fn(*mut c_void, u32) -> Span,
    pub(super) directory: unsafe extern "C" fn(*mut c_void, Span),
    pub(super) suspend: unsafe extern "C" fn(*mut c_void, bool),
    pub(super) run: unsafe extern "C" fn(
        *mut c_void,
        usize,
        *const c_char,
        Span,
        *mut c_void,
        *const Sink,
    ) -> Result,
    pub(super) configure: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char, u32, bool),
    pub(super) time: unsafe extern "C" fn(*mut c_void) -> u32,
    #[cfg(not(target_os = "none"))]
    pub(super) diagnostic:
        Option<unsafe extern "C" fn(*mut c_void, u32, usize, u32, *const c_char, bool)>,
}
#[repr(u32)]
pub(crate) enum Diagnostic {
    Progress,
    Failed,
    Done,
}
struct Transfer<'a> {
    ctx: *mut c_void,
    s: &'a Fetch,
    files: &'a Services,
    offset: usize,
    limit: usize,
    written: usize,
    next_heap_log: usize,
    started: u32,
    heartbeat: u32,
    response_started: bool,
    sd_full: bool,
    segment_boundary: bool,
}
impl Transfer<'_> {
    fn path(&self, slot: u32) -> Span {
        unsafe { (self.s.path)(self.ctx, slot) }
    }
    fn io(&self, op: Io, path: u32) -> usize {
        unsafe {
            (self.files.io)(
                self.ctx,
                op,
                0,
                self.path(path).data.cast(),
                core::ptr::null_mut(),
                0,
            )
        }
    }
    fn connected(&self) -> bool {
        unsafe { (self.files.flags)(self.ctx) & 16 != 0 }
    }
    fn keep_alive(&mut self) {
        let now = self.now();
        if now.wrapping_sub(self.heartbeat) < 5000 {
            return;
        }
        self.heartbeat = now;
        if !self.connected() {
            return;
        }
        unsafe {
            if !self.response_started {
                (self.files.length)(self.ctx, usize::MAX);
                (self.files.send)(self.ctx, 200, c"application/json".as_ptr(), Span::new(b""));
                self.response_started = true;
            }
            (self.files.chunk)(self.ctx, Span::new(b" \n"));
        }
    }
    fn send(&self, status: u16, body: Span) {
        unsafe {
            if !self.response_started {
                (self.files.send)(self.ctx, status, c"application/json".as_ptr(), body);
            } else if self.connected() {
                (self.files.chunk)(self.ctx, body);
                (self.files.chunk)(self.ctx, Span::new(b""));
            }
        }
    }
    fn now(&self) -> u32 {
        // SAFETY: this visit retains the time service and context.
        unsafe { (self.s.time)(self.ctx) }
    }
    fn diagnostic(&self, event: Diagnostic, text: &CStr, connected: bool) {
        #[cfg(target_os = "none")]
        {
            crate::net_log::fetch(
                event,
                self.written,
                self.now().wrapping_sub(self.started),
                text,
                connected,
                self.path(0).data,
            );
        }
        #[cfg(not(target_os = "none"))]
        if let Some(diagnostic) = self.s.diagnostic {
            unsafe {
                diagnostic(
                    self.ctx,
                    event as u32,
                    self.written,
                    self.now().wrapping_sub(self.started),
                    text.as_ptr(),
                    connected,
                );
            }
        }
    }
}
unsafe extern "C" fn write(ctx: *mut c_void, bytes: Span) -> bool {
    let t = unsafe { &mut *ctx.cast::<Transfer<'_>>() };
    unsafe { (t.files.watchdog)(t.ctx) };
    let len = if t.limit > 0 {
        bytes
            .len
            .min(t.offset.wrapping_add(t.limit).wrapping_sub(t.written))
    } else {
        bytes.len
    };
    let wrote = unsafe {
        (t.files.io)(
            t.ctx,
            Io::Write,
            0,
            core::ptr::null(),
            bytes.data.cast_mut(),
            len,
        )
    };
    if wrote != len {
        t.sd_full = true;
        return false;
    }
    t.written = t.written.wrapping_add(len);
    if t.written >= t.next_heap_log {
        // Progress is a per-MiB milestone, matching the original logging cadence.
        #[cfg(target_os = "none")]
        {
            crate::net_log::fetch(
                Diagnostic::Progress,
                t.written,
                0,
                c"",
                false,
                core::ptr::null(),
            );
        }
        #[cfg(not(target_os = "none"))]
        if let Some(diagnostic) = t.s.diagnostic {
            unsafe {
                diagnostic(
                    t.ctx,
                    Diagnostic::Progress as u32,
                    t.written,
                    0,
                    c"".as_ptr(),
                    false,
                )
            };
        }
        t.next_heap_log = t.written.wrapping_add(1024 * 1024);
    }
    t.keep_alive();
    if t.limit > 0 && t.written.wrapping_sub(t.offset) >= t.limit {
        t.segment_boundary = true;
        return false;
    }
    true
}
unsafe extern "C" fn rewind(ctx: *mut c_void) -> bool {
    let t = unsafe { &mut *ctx.cast::<Transfer<'_>>() };
    if t.offset > 0 {
        // An ignored range restarts at zero. Finish this response in one pass.
        t.limit = 0;
    }
    t.io(Io::Close, 2);
    t.written = 0;
    t.next_heap_log = 0;
    t.io(Io::CreatePlugin, 2) != 0
}
unsafe extern "C" fn poll(ctx: *mut c_void) -> bool {
    let t = unsafe { &mut *ctx.cast::<Transfer<'_>>() };
    unsafe { (t.files.watchdog)(t.ctx) };
    t.keep_alive();
    // Browser disconnect and upload cancellation have never cancelled this endpoint.
    false
}
unsafe extern "C" fn configure(ctx: *mut c_void, http: *mut c_void, same_origin: bool) {
    let t = unsafe { &*ctx.cast::<Transfer<'_>>() };
    unsafe { (t.s.configure)(t.ctx, http, c"CrossPoint".as_ptr(), 60000, same_origin) };
}
static SINK: Sink = Sink {
    write,
    rewind,
    poll,
    configure,
};

/// # Safety
/// The descriptor/context live through this synchronous call. Only the supplied
/// sink callbacks may reenter Rust during run; their state is exclusively loaned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xp_web_fetch(ctx: *mut c_void, services: *const Fetch) {
    let Some(s) = (unsafe { services.as_ref() }) else {
        return;
    };
    let Some(rpc) = (unsafe { s.request.as_ref() }) else {
        return;
    };
    let Some(files) = (unsafe { rpc.files.as_ref() }) else {
        return;
    };
    let r = RpcRequest {
        r: Request {
            ctx,
            services: files,
        },
        s: rpc,
    };
    let (offset, limit, method, body) = {
        let Some(root) = r.begin() else {
            return;
        };
        let integer = |key: &[u8]| {
            root.member(key)
                .integer()
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0) as isize as usize
        };
        let offset = integer(b"offset");
        let limit = integer(b"maxBytes").min(4 * 1024 * 1024);
        for (slot, key) in [b"url".as_slice(), b"dest"].into_iter().enumerate() {
            if root
                .member(key)
                .cstring(|p| unsafe { (s.prepare)(ctx, slot as u32, Span::new(p)) })
                .is_err()
            {
                r.send(400, c"{\"error\":\"bad url/dest\"}");
                return;
            }
        }
        let url = unsafe { (s.path)(ctx, 0).bytes() };
        let dest = unsafe { (s.path)(ctx, 1).bytes() };
        if url.is_empty() || !r.r.plugin_path(dest) {
            r.send(400, c"{\"error\":\"bad url/dest\"}");
            return;
        }
        let input = root.member(b"method");
        let method = match input.kind {
            Kind::Null => c"GET",
            Kind::String => {
                let Ok(text) = input.decoded() else {
                    r.send(503, c"{\"error\":\"out of memory\"}");
                    return;
                };
                let Some(method) = [c"GET", c"POST", c"PUT", c"PATCH", c"DELETE"]
                    .into_iter()
                    .find(|m| m.to_bytes().eq_ignore_ascii_case(super::c_bytes(&text)))
                else {
                    r.send(400, c"{\"error\":\"unsupported method\"}");
                    return;
                };
                method
            }
            _ => {
                r.send(400, c"{\"error\":\"method must be a string\"}");
                return;
            }
        };
        let input = root.member(b"body");
        if !matches!(input.kind, Kind::Null | Kind::String) {
            r.send(400, c"{\"error\":\"body must be a string\"}");
            return;
        }
        let mut body = super::Vec::new();
        if input.kind == Kind::String {
            let mut too_long = false;
            if input
                .text(|part| {
                    if body.len() + part.len() > 4096 {
                        too_long = true;
                        return Err(xp_core::json::reader::Error::Sink);
                    }
                    body.try_reserve(part.len())
                        .map_err(|_| xp_core::json::reader::Error::Sink)?;
                    body.extend_from_slice(part);
                    Ok(())
                })
                .is_err()
            {
                if too_long {
                    r.send(400, c"{\"error\":\"body over 4KB\"}");
                } else {
                    r.send(503, c"{\"error\":\"out of memory\"}");
                }
                return;
            }
        }
        if (method != c"GET" || !body.is_empty()) && (offset != 0 || limit != 0) {
            r.send(
                400,
                c"{\"error\":\"offset and maxBytes need a GET without a body\"}",
            );
            return;
        }
        if !r.headers(root, s.request_header) {
            r.send(503, c"{\"error\":\"out of memory\"}");
            return;
        }
        (offset, limit, method, body)
    };
    unsafe {
        (rpc.release)(ctx, true);
        (s.prepare)(ctx, 2, Span::new(b".part"));
    }
    let mut t = Transfer {
        ctx,
        s,
        files,
        offset,
        limit,
        written: offset,
        next_heap_log: offset,
        started: 0,
        heartbeat: 0,
        response_started: false,
        sd_full: false,
        segment_boundary: false,
    };
    if offset == 0 {
        let dest = unsafe { t.path(1).bytes() };
        if let Some(last) = dest.iter().rposition(|&b| b == b'/').filter(|&n| n > 0) {
            unsafe { (s.directory)(ctx, Span::new(dest.get(..last).unwrap_or(&[]))) };
        }
        t.io(Io::Remove, 2);
        if t.io(Io::CreatePlugin, 2) == 0 {
            r.send(500, c"{\"error\":\"cannot create file\"}");
            return;
        }
    } else {
        let open = t.io(Io::OpenAppend, 2) != 0;
        let size = if open { t.io(Io::Size, 2) } else { 0 };
        if !open || size != offset {
            if open {
                t.io(Io::Close, 2);
            }
            let mut out = super::json_output::Object::default();
            let body = out
                .text(b"error", b"offset mismatch")
                .and_then(|_| out.integer(b"bytes", size as i64))
                .and_then(|_| out.finish());
            let body = Span::new(body.unwrap_or(b"{\"error\":\"out of memory\"}"));
            t.send(409, body);
            return;
        }
    }
    unsafe {
        (s.suspend)(ctx, true);
    }
    t.started = unsafe { (s.time)(ctx) };
    t.heartbeat = t.started;
    // No Rust reference to t is held while the transport calls its sink.
    let result = unsafe {
        (s.run)(
            ctx,
            offset,
            method.as_ptr(),
            Span::new(&body),
            (&raw mut t).cast(),
            &SINK,
        )
    };
    if t.io(Io::IsOpen, 2) != 0 {
        t.io(Io::Flush, 2);
        t.io(Io::Close, 2);
    }
    let mut complete =
        result.complete || (t.segment_boundary && result.total > 0 && t.written >= result.total);
    let ok = (200..300).contains(&result.status);
    let mid_segment = t.segment_boundary && !complete && ok;
    if !complete && ok && !mid_segment {
        t.io(Io::Remove, 2);
        let error = if t.sd_full {
            c"sd write failed"
        } else {
            c"download truncated"
        };
        let mut out = super::json_output::Object::default();
        let body = out
            .text(b"error", error.to_bytes())
            .and_then(|_| out.integer(b"bytes", t.written as i64))
            .and_then(|_| out.boolean(b"complete", false))
            .and_then(|_| out.finish());
        let body = Span::new(body.unwrap_or(b"{\"error\":\"out of memory\"}"));
        t.diagnostic(Diagnostic::Failed, c"", false);
        t.send(502, body);
    } else {
        let mut error = core::ptr::null();
        if !ok {
            t.io(Io::Remove, 2);
            error = if result.status < 0 {
                c"transport failure"
            } else {
                c"http status"
            }
            .as_ptr();
        } else if complete {
            let replaced = unsafe {
                (files.io)(
                    ctx,
                    Io::Replace,
                    0,
                    t.path(2).data.cast(),
                    t.path(1).data.cast_mut(),
                    0,
                )
            };
            if replaced == 0 {
                t.io(Io::Remove, 2);
                complete = false;
                error = c"sd write failed".as_ptr();
            } else {
                unsafe {
                    (files.book)(ctx, 3, t.path(1).data.cast(), core::ptr::null());
                }
            }
        }
        let mut out = super::json_output::Object::default();
        let write = (|| {
            if !error.is_null() {
                out.text(b"error", unsafe { CStr::from_ptr(error).to_bytes() })?;
            }
            let detail = unsafe { result.error_body.bytes() };
            let detail = &detail[..xp_core::utf8::safe_truncate(detail)];
            if !detail.is_empty() {
                out.text(b"body", detail)?;
            }
            out.integer(b"status", i64::from(result.status))?;
            out.integer(b"bytes", t.written as i64)?;
            out.boolean(b"complete", complete)?;
            if result.total > 0 {
                out.integer(b"total", result.total as i64)?;
            }
            Ok::<_, ()>(())
        })();
        let body = Span::new(
            write
                .and_then(|_| out.finish())
                .unwrap_or(b"{\"error\":\"out of memory\"}"),
        );
        t.diagnostic(
            Diagnostic::Done,
            if mid_segment {
                c"segment done"
            } else if complete {
                c"complete"
            } else {
                c"failed"
            },
            t.connected(),
        );
        t.send(200, body);
    }
    unsafe {
        (s.suspend)(ctx, false);
    }
}
