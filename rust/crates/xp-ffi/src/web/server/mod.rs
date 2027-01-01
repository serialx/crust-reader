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
pub(super) mod device;
mod routes;
mod sdk;
pub(super) mod settings;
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
    #[cfg(not(crust_shipping))]
    fn xp_web_file_log(ctx: *mut c_void, event: u32, a: Span, b: Span);
    #[cfg(not(crust_shipping))]
    fn xp_web_transfer_log(
        ctx: *mut c_void,
        event: u32,
        x: Span,
        y: Span,
        a: usize,
        b: usize,
        c: usize,
    );
    #[cfg(not(crust_shipping))]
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
        // Finalize the status only when all borrowed services have returned.
        self.send_checked(status, mime, body);
    }
    fn content(&mut self, body: &[u8]) -> wire::Result<()> {
        self.reply.content(&mut self.channel, body)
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
impl<'s> Context<'s> {
    fn entry(&mut self) -> Entry<'_, 's> {
        #[cfg(crust_shipping)]
        {
            Loan(core::cell::Cell::from_mut(self))
        }
        #[cfg(not(crust_shipping))]
        {
            self.ptr()
        }
    }
    fn route_request(&mut self) -> Request<'_, 's> {
        Request {
            ctx: self.entry(),
            #[cfg(not(crust_shipping))]
            services: &FILES,
        }
    }
    fn argument(&self, key: &CStr) -> Span {
        let Some(req) = self.request() else {
            return EMPTY;
        };
        let key = key.to_bytes();
        match key {
            b"" => Span::new(&req.path),
            _ => match req.arg(key) {
                Some(v) => Span::new(v),
                None if self.usage == Use::Upload && key == b"path" => Span::new(b"/"),
                None => EMPTY,
            },
        }
    }

    fn buffer(&mut self, allocate: bool) -> *mut u8 {
        let app = &mut self.app;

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

    fn flags(&self) -> u32 {
        // SAFETY: show_hidden reads the setting synchronously on the loop task.
        u32::from(self.app.ap)
            | (u32::from(self.request().is_some_and(|r| r.method == b"OPTIONS")) << 1)
            | (u32::from(unsafe { xp_web_show_hidden() }) << 2)
            | 8
            | (u32::from(self.connected()) << 4)
            | (u32::from(xp_web_plugins_enabled()) << 5)
    }

    fn protected_path(&mut self, path: &[u8]) -> bool {
        let bytes = c_bytes(path);

        let mut scratch = Vec::new();
        if scratch.try_reserve_exact(bytes.len() + 1).is_err() {
            if self.usage != Use::Ws {
                self.app.http_oom = true;
            } else {
                self.ws_oom = true;
            }
            return true;
        }
        scratch.resize(bytes.len() + 1, 0);
        crate::web_jobs::paths::sensitive(bytes, &mut scratch)
    }
}

// A request may share its writer with Output, and the older endpoints still
// take a void pointer. Only Context::entry creates this loan. Copies share
// the same lifetime and cannot cross tasks.
#[cfg(crust_shipping)]
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Loan<'a, 's>(&'a core::cell::Cell<Context<'s>>);

#[cfg(crust_shipping)]
impl Request<'_, '_> {
    pub(super) fn ptr(&self) -> *mut c_void {
        self.ctx.0.as_ptr().cast()
    }

    // Keep this private. Only the non-reentrant leaves below get a temporary
    // borrow. No callback into route policy or another request method runs
    // inside it, and no reference to Context can leave it.
    fn visit<T>(&self, leaf: impl FnOnce(&mut Context<'_>) -> T) -> T {
        // SAFETY: entry holds the exclusive session until dispatch returns.
        // The loop task serializes all visits and descriptor callbacks.
        leaf(unsafe { &mut *self.ctx.0.as_ptr() })
    }

    pub(super) fn argument(&self, key: &CStr) -> Span {
        self.visit(|c| c.argument(key))
    }
    pub(super) fn cache_matches(&self, tag: &[u8]) -> bool {
        self.visit(|c| config::matches_tag(c.cache_tag().unwrap_or_default(), tag))
    }
    pub(super) fn release_argument(&self) {
        // The wire request already owns its arguments.
    }
    pub(super) fn memory_error(&self) -> &'static [u8] {
        // SAFETY: the translation is a terminated string in firmware storage.
        unsafe { CStr::from_ptr(xp_web_memory_error()).to_bytes() }
    }
    pub(super) fn response(&self, status: u16, mime: &CStr, body: Option<&[u8]>) {
        self.visit(|c| c.send(status, mime.to_bytes(), body.unwrap_or_default()))
    }
    pub(super) fn add_header(&self, key: &CStr, value: &[u8]) {
        self.visit(|c| c.reply.header(key.to_bytes(), value))
    }
    #[inline(never)]
    pub(super) fn chunk(&self, bytes: &[u8]) {
        self.visit(|c| {
            let _ = c.content(bytes);
        })
    }
    pub(super) fn length(&self, n: usize) {
        self.visit(|c| c.reply.length(n))
    }
    pub(super) fn io(
        &self,
        op: Io,
        slot: u32,
        path: *const c_char,
        data: *mut u8,
        len: usize,
    ) -> usize {
        self.visit(|c| {
            // SAFETY: the route lends the path or buffer required by op
            // until this synchronous file or channel operation returns.
            unsafe { c.file(op, slot as usize, path, data, len) }
        })
    }
    pub(super) fn book_paths(&self, op: u32, path: *const c_char, target: *const c_char) -> bool {
        self.visit(|c| {
            // SAFETY: the terminated source and optional destination are
            // retained by the caller through the cache and file operations.
            unsafe { storage::book(c, op, path, target) }
        })
    }
    pub(super) fn protected_path(&self, path: &[u8]) -> bool {
        self.visit(|c| c.protected_path(path))
    }
    pub(super) fn buffer(&self, allocate: bool) -> *mut u8 {
        self.visit(|c| c.buffer(allocate))
    }
    pub(super) fn flags(&self) -> u32 {
        self.visit(|c| c.flags())
    }
    pub(super) fn watchdog(&self) {
        // SAFETY: only the loop task dispatches requests.
        unsafe { xp_web_watchdog() }
    }
    pub(super) fn yield_task(&self) {
        // SAFETY: the loop task retains its session across a scheduler yield.
        unsafe { xp_web_yield() }
    }
}

// Request::page only queries If-None-Match.
#[cfg(not(crust_shipping))]
unsafe extern "C" fn if_none_match(p: *mut c_void, _: *const c_char) -> Span {
    context(p).cache_tag().map_or(EMPTY, Span::new)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn send(p: *mut c_void, code: u16, mime: *const c_char, data: Span) {
    context(p).send(code, CStr::from_ptr(mime).to_bytes(), data.bytes());
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn send_asset(p: *mut c_void, data: Span, mime: *const c_char) {
    send(p, 200, mime, data)
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn send_json(p: *mut c_void, code: u16, body: *const c_char) {
    context(p).send(code, b"application/json", CStr::from_ptr(body).to_bytes())
}
pub(super) fn ticks() -> u32 {
    // SAFETY: the loop task reads the monotonic clock synchronously.
    unsafe { xp_web_ticks() }
}
#[cfg(not(crust_shipping))]
unsafe extern "C" fn time(_: *mut c_void) -> u32 {
    xp_web_ticks()
}
#[cfg(not(crust_shipping))]
mod oracle {
    use super::*;
    unsafe extern "C" fn argument(p: *mut c_void, name: *const c_char) -> Span {
        if name.is_null() {
            return EMPTY;
        }
        context(p).argument(CStr::from_ptr(name))
    }
    unsafe extern "C" fn header(p: *mut c_void, key: *const c_char, value: Span) {
        context(p)
            .reply
            .header(CStr::from_ptr(key).to_bytes(), value.bytes())
    }
    unsafe extern "C" fn chunk(p: *mut c_void, data: Span) {
        let _ = context(p).content(data.bytes());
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
    unsafe extern "C" fn watchdog(_: *mut c_void) {
        xp_web_watchdog()
    }
    unsafe extern "C" fn yield_task(_: *mut c_void) {
        xp_web_yield()
    }
    unsafe extern "C" fn memory(_: *mut c_void) -> *const c_char {
        xp_web_memory_error()
    }
    unsafe extern "C" fn book(
        p: *mut c_void,
        op: u32,
        path: *const c_char,
        target: *const c_char,
    ) -> bool {
        storage::book(context(p), op, path, target)
    }

    unsafe extern "C" fn buffer(p: *mut c_void, allocate: bool) -> *mut u8 {
        context(p).buffer(allocate)
    }
    unsafe extern "C" fn flags(p: *mut c_void) -> u32 {
        context(p).flags()
    }
    unsafe extern "C" fn sensitive(p: *mut c_void, path: *const c_char) -> bool {
        context(p).protected_path(CStr::from_ptr(path).to_bytes())
    }
    pub(super) const FILES: Services = Services {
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
        diagnostic: xp_web_file_log,
        memory_error: memory,
    };
}
#[cfg(not(crust_shipping))]
use oracle::FILES;
#[cfg(not(crust_shipping))]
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
#[cfg(not(crust_shipping))]
const JOBS: jobs::JobServices = jobs::JobServices {
    #[cfg(not(crust_shipping))]
    files: &FILES,
    time,
    send: send_json,
    #[cfg(not(crust_shipping))]
    diagnostic: Some(xp_web_job_log),
};
impl Context<'_> {
    #[cfg(crust_shipping)]
    fn job(&mut self, route: u32) {
        // Keep the queue separate from the channel while a reply is written.
        let mut slot = self.app.jobs.take();
        jobs::route(self.route_request(), &mut slot, route);
        self.app.jobs = slot;
    }
    #[cfg(not(crust_shipping))]
    fn job(&mut self, route: u32) {
        let queue = self
            .app
            .jobs
            .as_deref_mut()
            .map_or(ptr::null_mut(), ptr::from_mut);
        unsafe { jobs::xp_web_job_route(self.entry(), &JOBS, queue, allocate_queue, route) }
    }
}

fn xp_web_memory_error() -> *const c_char {
    crate::app::web_services::tr(xp_core::i18n::ids::STR_MEMORY_ERROR)
}

impl Context<'_> {
    fn send_checked(&mut self, status: u16, mime: &[u8], body: &[u8]) {
        #[cfg(crust_board_panic)]
        if crate::take_web_allocation_failure() {
            let text = self.route_request().memory_error();
            return self
                .reply
                .send(&mut self.channel, self.minor, 503, b"text/plain", text);
        }
        self.reply
            .send(&mut self.channel, self.minor, status, mime, body);
    }
}
