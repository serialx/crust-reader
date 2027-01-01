//! Rust transport behind the application's guest-owned placement slots.
extern crate alloc;
use super::{Handle, Span, c_char};
use crate::device::radio::Tcp;
use alloc::{alloc::alloc, boxed::Box, vec::Vec};
use core::{alloc::Layout, ffi::CStr, ptr};
use crust_board::http::{
    Buffer, Connect, Error, Facts, Request, Response, Result, Sink, Stream, Url,
};

static FAILED: esp_sync::NonReentrantMutex<bool> = esp_sync::NonReentrantMutex::new(false);
pub(in crate::device) fn memory_error() {
    FAILED.with(|pending| *pending = true);
}
#[unsafe(no_mangle)]
extern "C" fn board_network_oom() -> bool {
    FAILED.with(core::mem::take)
}
impl Span {
    pub(super) fn from(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            len: bytes.len(),
        }
    }
    /// The synchronous caller retains this range through this invocation.
    pub(super) unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: function contract supplies a non-null live span of len bytes.
        unsafe { core::slice::from_raw_parts(self.data, self.len) }
    }
}
impl Stream for Tcp {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        Tcp::read(self, b)
    }
    fn write(&mut self, b: &[u8]) -> Result<usize> {
        Tcp::write(self, b)
    }
}
pub(super) enum Connection {
    Plain(Tcp),
    Secure(crust_board::tls::Session<Tcp>),
}
impl Stream for Connection {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        match self {
            Self::Plain(s) => s.read(b),
            Self::Secure(s) => s.read(b),
        }
    }
    fn write(&mut self, b: &[u8]) -> Result<usize> {
        match self {
            Self::Plain(s) => s.write(b),
            Self::Secure(s) => s.write(b),
        }
    }
}

pub(super) struct Board;
impl Connect for Board {
    type Connection = Connection;
    fn connect(&mut self, origin: Url<'_>, timeout: u32) -> Result<Connection> {
        use crate::device::heap;
        let connect = || Tcp::connect(origin.host, origin.port, timeout);
        let mut tcp = connect()?;
        if !origin.tls {
            return Ok(Connection::Plain(tcp));
        }
        // Only a failed handshake gets a second connection. A DNS/TCP
        // failure returns directly, matching SecureClient::connect.
        for fallback in [false, true] {
            let start = embassy_time::Instant::now();
            let free = heap::start_handshake();
            let session = crust_board::tls::Session::open(tcp, origin.host, fallback);
            let low = heap::end_handshake();
            esp_println::println!(
                "TLS ok={} fallback={} us={} before={} low={} after={}",
                session.is_ok(),
                fallback,
                start.elapsed().as_micros(),
                free,
                low,
                esp_alloc::HEAP.free()
            );
            match session {
                Ok(tls) => return Ok(Connection::Secure(tls)),
                Err(Error::Memory) => return Err(Error::Memory),
                Err(e) if fallback => return Err(e),
                Err(_) => tcp = connect()?,
            }
        }
        unreachable!()
    }
    fn millis(&self) -> u32 {
        crate::device::millis()
    }
}

#[derive(Default)]
pub(super) struct Client {
    pub request: Request,
    pub response: Response,
    pub error: Option<Error>,
    combined: Buffer,
    active: *const Response,
}
impl Client {
    pub(super) fn check(&mut self, result: Result<()>) -> bool {
        if let Err(e) = result {
            if e == Error::Memory {
                memory_error();
            }
            self.error.get_or_insert(e);
        }
        self.error.is_none()
    }
    fn view(&self) -> &Response {
        // SAFETY: During a chunk the caller borrows the response through
        // its callback. Outside that interval this pointer is always null.
        unsafe { self.active.as_ref() }.unwrap_or(&self.response)
    }
    pub(super) fn auth(&mut self, user: &[u8], pass: &[u8]) -> Result<()> {
        if user.is_empty() {
            return Ok(());
        }
        self.request
            .headers
            .field(b"Authorization", &basic(user, pass)?)
    }
}
pub(super) fn basic(user: &[u8], pass: &[u8]) -> Result<Vec<u8>> {
    let mut text = Buffer::default();
    text.append(user)?;
    text.append(b":")?;
    text.append(pass)?;
    let mut encoded = Vec::new();
    let size = text.bytes().len().div_ceil(3) * 4 + 6;
    encoded.try_reserve_exact(size).map_err(|_| Error::Memory)?;
    encoded.extend_from_slice(b"Basic ");
    encoded.resize(size, 0);
    base64::encode_config_slice(text.bytes(), base64::STANDARD, &mut encoded[6..]);
    Ok(encoded)
}

pub(super) fn allocate<T>(value: T) -> *mut T {
    let layout = Layout::new::<T>();
    assert!(layout.size() > 0);
    // SAFETY: nonempty layout, one matching Box::from_raw by the owner.
    let raw = unsafe { alloc(layout) }.cast::<T>();
    if raw.is_null() {
        memory_error();
    } else {
        // SAFETY: new allocation is aligned for T and still uninitialized.
        unsafe { raw.write(value) };
    }
    raw
}

#[unsafe(no_mangle)]
extern "C" fn board_client_open(_: bool) -> *mut Client {
    allocate(Client::default())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_client_close(raw: *mut Client) {
    if !raw.is_null() {
        // SAFETY: one matching release of the live client created by allocate.
        drop(unsafe { Box::from_raw(raw) });
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_http_begin(client: &mut Client, url: Span) -> bool {
    // SAFETY: the native text lives until begin returns.
    let result = client.request.begin(unsafe { url.bytes() });
    client.check(result)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_http_config(
    client: &mut Client,
    timeout: u32,
    agent: Span,
    version: Span,
    user: Span,
    pass: Span,
) {
    client.request.timeout = timeout;
    let result = (|| {
        // SAFETY: the configuration loans its agent prefix for this call.
        client.request.agent.set(unsafe { agent.bytes() })?;
        // SAFETY: the version is a static string.
        client.request.agent.append(unsafe { version.bytes() })?;
        // SAFETY: the configuration retains the username until return.
        let user = unsafe { user.bytes() };
        // SAFETY: the configuration retains this password until return.
        client.auth(user, unsafe { pass.bytes() })
    })();
    client.check(result);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_http_add(client: &mut Client, name: Span, value: Span) {
    // SAFETY: header name borrowed until this call returns.
    let name = unsafe { name.bytes() };
    // SAFETY: the same callback loans the field value.
    let result = client.request.headers.field(name, unsafe { value.bytes() });
    client.check(result);
}
#[repr(C)]
struct Callbacks {
    context: Handle,
    chunk: extern "C" fn(Handle, Span, &Facts) -> bool,
    abort: Option<extern "C" fn(Handle) -> bool>,
}
struct Consumer<'a> {
    raw: *mut Client,
    callbacks: &'a Callbacks,
}
impl Sink for Consumer<'_> {
    fn aborted(&mut self) -> bool {
        self.callbacks
            .abort
            .is_some_and(|f| f(self.callbacks.context))
    }
    fn chunk(&mut self, data: &[u8], response: &Response) -> Result<()> {
        // SAFETY: the session slot outlives this synchronous send. No client
        // access overlaps except read-only header lookups during this call.
        unsafe { (*self.raw).active = response };
        let keep =
            (self.callbacks.chunk)(self.callbacks.context, Span::from(data), &response.facts);
        // SAFETY: the callback returned and no longer borrows these fields.
        unsafe { (*self.raw).active = ptr::null() };
        // A rejected chunk is a short write. Only the caller's explicit
        // cancellation flag maps to Facts::aborted.
        if keep { Ok(()) } else { Err(Error::Storage) }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_http_send(
    raw: *mut Client,
    method: *const c_char,
    body: Span,
    callbacks: &Callbacks,
    output: &mut Facts,
) -> i32 {
    // SAFETY: HTTP verbs are terminated strings retained by the app.
    let Ok(method) = unsafe { CStr::from_ptr(method) }.to_str() else {
        return -1;
    };
    // SAFETY: the caller owns the request body until send returns.
    let body = unsafe { body.bytes() };
    let mut response = Response::default();
    let mut sink = Consumer { raw, callbacks };
    // SAFETY: the client belongs to this transfer. Move the request out
    // so a nested response-header lookup may borrow the slot exclusively.
    let request = unsafe { core::mem::take(&mut (*raw).request) };
    // SAFETY: no configuration changes while the request is in progress.
    let failure = unsafe { (*raw).error };
    let result = if let Some(e) = failure {
        Err(e)
    } else {
        request.send(&mut Board, method, body, &mut sink, &mut response)
    };
    *output = response.facts;
    // SAFETY: the final callback has returned the exclusive client loan.
    let client = unsafe { &mut *raw };
    client.request = request;
    client.response = response;
    client.check(result);
    if output.status == 0 {
        -1
    } else {
        output.status
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn board_http_get(
    client: &mut Client,
    key: *const c_char,
    combined: bool,
) -> Span {
    // SAFETY: name is a terminated static lookup key.
    let name = unsafe { CStr::from_ptr(key) }.to_bytes();
    if !combined {
        return Span::from(client.view().field(name).unwrap_or_default());
    }
    match client.view().combined(name) {
        Ok(value) => {
            client.combined = value;
            Span::from(client.combined.bytes())
        }
        Err(e) => {
            client.check(Err(e));
            Span::default()
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn board_http_at(
    client: &Client,
    index: usize,
    name: &mut Span,
    value: &mut Span,
) -> bool {
    let Some((k, v)) = client.view().fields().nth(index) else {
        return false;
    };
    *name = Span::from(k);
    *value = Span::from(v);
    true
}
