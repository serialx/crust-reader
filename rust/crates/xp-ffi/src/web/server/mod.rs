//! One loop-task owner for HTTP, DAV and both WebSocket clients. The
//! endpoint descriptors are the handlers' original synchronous interfaces.
//! In this owner request arguments, response writing, transfers and jobs
//! stay inside Rust. Only named physical operations cross into the HAL.
use super::*;
use crate::web_jobs::request::{sync_field, Page};
use alloc::boxed::Box;
use core::{ffi::CStr, mem, ptr};
use storage::{Files, Use};
use xp_core::web_wire::{
    self as wire,
    response::Reply,
    session::{Http, Service, Sockets},
    websocket as ws, Application as A, Output as Write, Route,
};
mod dav;
mod device;
#[cfg(target_os = "none")]
pub(super) use device::Manifest;
mod routes;
mod sdk;
mod settings;
mod storage;
mod transfers;
pub(crate) use routes::Server;

unsafe extern "C" {
    fn xp_web_ticks() -> u32;
    fn xp_web_yield();
    fn xp_web_watchdog();
    fn xp_web_show_hidden() -> bool;
    pub(super) safe fn xp_web_plugins_enabled() -> bool;

    fn xp_web_sha1(key: Span, guid: Span, result: *mut u8);
    #[cfg(not(target_os = "none"))]
    fn xp_web_file_log(ctx: *mut c_void, event: u32, a: Span, b: Span);
    #[cfg(not(target_os = "none"))]
    fn xp_web_transfer_log(
        ctx: *mut c_void,
        event: u32,
        x: Span,
        y: Span,
        a: usize,
        b: usize,
        c: usize,
    );
    #[cfg(not(target_os = "none"))]
    fn xp_web_job_log(ctx: *mut c_void, event: u32, id: u32, plugin: Span, action: Span);
}

struct Handlers {
    files: Files,
    text: [Vec<u8>; 11],
    upload: Upload,
    failed_part: bool,
    http_oom: bool,
    font: fonts::Upload,
    plugin: plugins::Upload,
    ws: WsUpload,
    client: u8,
    dav: dav::Put,
    jobs: Option<Box<jobs::Queue>>,
    buffer: Vec<u8>,
    cancelled: bool,
    cancel_latch: Option<u8>,
    connected: bool,
    ap: bool,
}
impl Handlers {
    fn new(ap: bool) -> Result<Self> {
        Ok(Self {
            files: Files::new()?,
            text: Default::default(),
            upload: Default::default(),
            failed_part: false,
            http_oom: false,
            font: Default::default(),
            plugin: Default::default(),
            ws: WsUpload {
                client: 255,
                ..Default::default()
            },
            client: 255,
            dav: Default::default(),
            jobs: None,
            buffer: Vec::new(),
            cancelled: false,
            cancel_latch: None,
            connected: true,
            ap,
        })
    }
}

// No socket handles escape the session. The relay and fetch paths can
// borrow only the active HTTP writer and the inactive listeners.
trait Client: Write {
    fn connected(&self) -> bool;
    fn suspend(&mut self, app: &mut Handlers) -> wire::Result<()>;
    fn resume(&mut self) -> bool;
    fn copy_file(&mut self, path: &CStr) -> bool;
}
enum Channel<'a> {
    Part(&'a wire::Request),
    Http {
        request: Option<wire::Request>,
        client: &'a mut dyn Client,
    },
    Ws(&'a mut dyn Write),
    Stop,
}
impl Write for Channel<'_> {
    fn write(&mut self, data: &[u8]) -> wire::Result<()> {
        match self {
            Self::Http { client, .. } => client.write(data),
            Self::Ws(out) => out.write(data),
            _ => Err(wire::Error::Stalled),
        }
    }
    fn flush(&mut self) -> wire::Result<()> {
        match self {
            Self::Http { client, .. } => client.flush(),
            Self::Ws(out) => out.flush(),
            _ => Err(wire::Error::Stalled),
        }
    }
}
struct Context<'a> {
    app: &'a mut Handlers,
    channel: Channel<'a>,
    usage: Use,
    minor: u8,
    reply: Reply,
    scratch: Vec<u8>,
    ip: [u8; 16],
    physical: *mut c_void,
    power: Option<crate::http_transfer::abi::GuardToken>,
    failed: bool,
    ws_oom: bool,
}
impl<'a> Context<'a> {
    fn new(app: &'a mut Handlers, channel: Channel<'a>, usage: Use) -> Self {
        let minor = match &channel {
            Channel::Http {
                request: Some(r), ..
            } => r.minor,
            _ => 1,
        };
        Self {
            app,
            channel,
            usage,
            minor,
            reply: Reply::default(),
            scratch: Vec::new(),
            ip: [0; 16],
            physical: ptr::null_mut(),
            power: None,
            failed: false,
            ws_oom: false,
        }
    }
    fn cache_tag(&self) -> Option<&[u8]> {
        // If-None-Match is already collected in wire::HEADERS order.
        self.request().map(|r| r.headers[1].as_slice())
    }
    fn request(&self) -> Option<&wire::Request> {
        match &self.channel {
            Channel::Http { request, .. } => request.as_ref(),
            Channel::Part(r) => Some(r),
            _ => None,
        }
    }
    fn connected(&self) -> bool {
        !self.failed
            && match &self.channel {
                Channel::Http { client, .. } => client.connected(),
                Channel::Part(_) => self.app.connected && !self.app.cancelled,
                _ => true,
            }
    }
    fn send(&mut self, status: u16, mime: &[u8], body: &[u8]) {
        if self.app.http_oom {
            self.reply.memory_error();
        }
        self.reply
            .send(&mut self.channel, self.minor, status, mime, body);
    }
    unsafe fn content(&mut self, body: Span) -> wire::Result<()> {
        self.reply.content(&mut self.channel, body.bytes())
    }
    fn ptr(&mut self) -> *mut c_void {
        ptr::from_mut(self).cast()
    }
}
impl Drop for Context<'_> {
    fn drop(&mut self) {
        if self.usage == Use::General {
            self.app.files.reset()
        }
    }
}

// The context pointer is created by Context::ptr, used synchronously and
// never retained. Each leaf borrows only until its return. The separate
// policy object is moved out of Handlers before an event can mutate it.
unsafe fn context<'a>(p: *mut c_void) -> &'a mut Context<'a> {
    &mut *p.cast::<Context<'a>>()
}
const EMPTY: Span = Span {
    data: ptr::null(),
    len: 0,
};
unsafe extern "C" fn argument(p: *mut c_void, name: *const c_char) -> Span {
    if name.is_null() {
        return EMPTY;
    }
    let c = context(p);
    let Some(req) = c.request() else { return EMPTY };
    let key = CStr::from_ptr(name).to_bytes();
    match key {
        b"" => Span::new(&req.path),
        _ => match req.arg(key) {
            Some(v) => Span::new(v),
            None if c.usage == Use::Upload && key == b"path" => Span::new(b"/"),
            None => EMPTY,
        },
    }
}
// Request::page only queries If-None-Match.
unsafe extern "C" fn if_none_match(p: *mut c_void, _: *const c_char) -> Span {
    context(p).cache_tag().map_or(EMPTY, Span::new)
}
unsafe extern "C" fn send(p: *mut c_void, code: u16, mime: *const c_char, data: Span) {
    context(p).send(code, CStr::from_ptr(mime).to_bytes(), data.bytes());
}
unsafe extern "C" fn send_asset(p: *mut c_void, data: Span, mime: *const c_char) {
    send(p, 200, mime, data)
}
unsafe extern "C" fn send_json(p: *mut c_void, code: u16, body: *const c_char) {
    context(p).send(code, b"application/json", CStr::from_ptr(body).to_bytes())
}
unsafe extern "C" fn header(p: *mut c_void, key: *const c_char, value: Span) {
    context(p)
        .reply
        .header(CStr::from_ptr(key).to_bytes(), value.bytes())
}
unsafe extern "C" fn chunk(p: *mut c_void, data: Span) {
    let _ = context(p).content(data);
}
unsafe extern "C" fn length(p: *mut c_void, n: usize) {
    context(p).reply.length(n)
}
unsafe extern "C" fn io(
    p: *mut c_void,
    op: Io,
    index: u32,
    path: *const c_char,
    data: *mut u8,
    len: usize,
) -> usize {
    context(p).file(op, index as usize, path, data, len)
}
unsafe extern "C" fn buffer(p: *mut c_void, allocate: bool) -> *mut u8 {
    let app = &mut context(p).app;
    let buffer = &mut app.buffer;
    *buffer = Vec::new();
    if !allocate {
        return ptr::null_mut();
    }
    if buffer.try_reserve_exact(BUFFER_CAPACITY).is_err() {
        app.http_oom = true;
        return ptr::null_mut();
    }
    buffer.resize(BUFFER_CAPACITY, 0);
    buffer.as_mut_ptr()
}
unsafe extern "C" fn watchdog(_: *mut c_void) {
    xp_web_watchdog()
}
unsafe extern "C" fn yield_task(_: *mut c_void) {
    xp_web_yield()
}
unsafe extern "C" fn time(_: *mut c_void) -> u32 {
    xp_web_ticks()
}
unsafe extern "C" fn memory(_: *mut c_void) -> *const c_char {
    xp_web_memory_error()
}
unsafe extern "C" fn flags(p: *mut c_void) -> u32 {
    let c = context(p);
    u32::from(c.app.ap)
        | (u32::from(c.request().is_some_and(|r| r.method == b"OPTIONS")) << 1)
        | (u32::from(xp_web_show_hidden()) << 2)
        | 8
        | (u32::from(c.connected()) << 4)
        | (u32::from(xp_web_plugins_enabled()) << 5)
}
unsafe extern "C" fn book(
    p: *mut c_void,
    op: u32,
    path: *const c_char,
    target: *const c_char,
) -> bool {
    storage::book(context(p), op, path, target)
}
unsafe extern "C" fn sensitive(p: *mut c_void, path: *const c_char) -> bool {
    let bytes = CStr::from_ptr(path).to_bytes();
    let mut scratch = Vec::new();
    if scratch.try_reserve_exact(bytes.len() + 1).is_err() {
        let c = context(p);
        if c.usage != Use::Ws {
            c.app.http_oom = true;
        } else {
            c.ws_oom = true;
        }
        return true;
    }
    scratch.resize(bytes.len() + 1, 0);
    crate::web_jobs::paths::sensitive(bytes, &mut scratch)
}
const FILES: Services = Services {
    argument,
    send,
    header,
    chunk,
    length,
    io,
    sensitive,
    book,
    buffer,
    watchdog,
    yield_task,
    flags,
    #[cfg(not(target_os = "none"))]
    diagnostic: xp_web_file_log,
    memory_error: memory,
};

unsafe extern "C" fn allocate_queue(p: *mut c_void) -> *mut jobs::Queue {
    let slot = &mut context(p).app.jobs;
    if slot.is_none() {
        let raw: *mut jobs::Queue =
            alloc::alloc::alloc(core::alloc::Layout::new::<jobs::Queue>()).cast();
        if raw.is_null() {
            return ptr::null_mut();
        }
        jobs::xp_web_job_init(raw);
        *slot = Some(Box::from_raw(raw));
    }
    slot.as_deref_mut().map_or(ptr::null_mut(), ptr::from_mut)
}
const JOBS: jobs::JobServices = jobs::JobServices {
    files: &FILES,
    time,
    send: send_json,
    #[cfg(not(target_os = "none"))]
    diagnostic: Some(xp_web_job_log),
};
impl Context<'_> {
    fn job(&mut self, route: u32) {
        let queue = self
            .app
            .jobs
            .as_deref_mut()
            .map_or(ptr::null_mut(), ptr::from_mut);
        unsafe { jobs::xp_web_job_route(self.ptr(), &JOBS, queue, allocate_queue, route) }
    }
}

fn xp_web_memory_error() -> *const c_char {
    crate::app::web_services::tr(xp_core::i18n::ids::STR_MEMORY_ERROR)
}
