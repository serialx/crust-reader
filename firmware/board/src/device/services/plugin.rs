//! Event and catalog requests. The application supplies expanded strings,
//! a size policy and a placement slot. The response remains valid until
//! xp_event_release, including while the application extracts a token.
extern crate alloc;
use super::super::hardware::board_file;
use super::{
    Handle, ReadOnly, Span, c_char,
    http::{Board, Client},
};
use alloc::vec::Vec;
use core::{ffi::CStr, ptr};
use crust_board::http::{Buffer, Error, Response, Result, Sink};

unsafe extern "C" {
    safe fn board_http_leaves() -> ReadOnly;
    safe fn xp_event_now() -> u32;
    fn xp_event_remove(path: *const c_char);
}

type Receive = extern "C" fn(usize, usize, usize, &mut usize) -> bool;
#[repr(C)]
struct Answer {
    body: Span,
    status: i32,
    failed: bool,
    complete: bool,
}
#[repr(C)]
struct Transport {
    leaves: ReadOnly,
    context: *mut Exchange,
    send: extern "C" fn(&mut Exchange, Receive, &mut Answer) -> bool,
    close: extern "C" fn(&mut Exchange, *const Answer),
    token_path: Span,
}
#[derive(Default)]
struct Exchange {
    client: Client,
    method: Buffer,
    body: Span,
    dest: *const c_char,
    limit: usize,
    start: u32,
    timeout: u32,
    answer: Vec<u8>,
}
const _: () = assert!(
    size_of::<Exchange>() <= (160 + 28) * size_of::<usize>() && align_of::<Exchange>() <= 8
);

struct File(usize);
impl File {
    fn open(path: *const c_char) -> Result<Self> {
        // SAFETY: the application borrows a terminated path through close.
        // Use Files.cpp's Open with create, truncate and write.
        let id = unsafe { board_file(0, 0, path.addr(), 0, 1 | 4 | 16) };
        if id == 0 || id == u64::MAX {
            return Err(Error::Storage);
        }
        Ok(Self(id as usize))
    }
    fn write(&mut self, b: &[u8]) -> Result<()> {
        // SAFETY: the synchronous Write operation borrows this slice until return.
        if unsafe { board_file(11, self.0, b.as_ptr().addr(), b.len(), 0) } == b.len() as u64 {
            Ok(())
        } else {
            Err(Error::Storage)
        }
    }
    fn flush(&mut self) -> bool {
        // SAFETY: the live slot has no open loans during Flush.
        unsafe { board_file(12, self.0, 0, 0, 0) == 1 }
    }
}
impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: one Close per successful Open, after the last write.
        unsafe { board_file(9, self.0, 0, 0, 0) };
    }
}

struct Target<'a> {
    file: Option<File>,
    text: &'a mut Vec<u8>,
    receive: Receive,
    limit: usize,
    reserved: usize,
    written: usize,
    start: u32,
    timeout: u32,
}
fn expired(start: u32, timeout: u32) -> bool {
    timeout != 0 && xp_event_now().wrapping_sub(start) >= timeout
}
impl Sink for Target<'_> {
    fn aborted(&mut self) -> bool {
        expired(self.start, self.timeout)
    }
    fn chunk(&mut self, b: &[u8], r: &Response) -> Result<()> {
        if self.file.is_some() {
            self.reserved = 0;
        } else if self.written == 0
            && r.facts.known_length
            && r.field(b"transfer-encoding").unwrap_or_default().is_empty()
        {
            self.reserved = r.facts.length;
        }
        if self.reserved > self.limit
            || !(self.receive)(self.written, b.len(), self.limit, &mut self.reserved)
        {
            return Err(Error::Storage);
        }
        if let Some(file) = &mut self.file {
            file.write(b)?;
        } else {
            self.text
                .try_reserve_exact(b.len().max(self.reserved.saturating_sub(self.written)))
                .map_err(|_| Error::Memory)?;
            self.text.extend_from_slice(b);
        }
        self.written += b.len();
        Ok(())
    }
}
extern "C" fn send(r: &mut Exchange, receive: Receive, out: &mut Answer) -> bool {
    if r.client.error.is_some() || expired(r.start, r.timeout) {
        return false;
    }
    let Ok(method) = core::str::from_utf8(r.method.bytes()) else {
        return false;
    };
    let file = if r.dest.is_null() {
        None
    } else {
        let Ok(file) = File::open(r.dest) else {
            return false;
        };
        Some(file)
    };
    let mut target = Target {
        file,
        text: &mut r.answer,
        receive,
        limit: r.limit,
        reserved: 0,
        written: 0,
        start: r.start,
        timeout: r.timeout,
    };
    // SAFETY: the event or catalog retains its payload until the request returns.
    let body = unsafe { r.body.bytes() };
    let result = r.client.request.send(
        &mut Board,
        method,
        body,
        &mut target,
        &mut r.client.response,
    );
    let failed = matches!(result, Err(Error::Memory | Error::Storage))
        || target.file.as_mut().is_some_and(|f| !f.flush());
    drop(target);
    let facts = r.client.response.facts;
    r.client.check(result);
    *out = Answer {
        body: Span::from(&r.answer),
        status: if facts.status == 0 { -1 } else { facts.status },
        failed,
        complete: facts.complete,
    };
    true
}
extern "C" fn close(r: &mut Exchange, failure: *const Answer) {
    if !failure.is_null() && !r.dest.is_null() {
        // SAFETY: the failed, closed destination is still retained by the caller.
        unsafe { xp_event_remove(r.dest) };
    }
}
impl Exchange {
    fn configure(&mut self, raw: &[u8], method: &[u8]) -> Result<()> {
        const HEX: &[u8] = b"0123456789ABCDEF";
        self.method.set(method)?;
        let request = &mut self.client.request;
        request.timeout = 30000;
        request.agent.set(b"CrossPoint")?;
        for &b in raw {
            if b.is_ascii_graphic() {
                request.url.append(&[b])?;
            } else {
                request
                    .url
                    .append(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]])?;
            }
        }
        crust_board::http::Url::parse(request.url.bytes())?;
        Ok(())
    }
    fn prepare(
        &mut self,
        url: Span,
        method: &[u8],
        body: Span,
        dest: *const c_char,
        limit: usize,
        out: &mut Transport,
    ) {
        self.dest = dest;
        self.limit = limit;
        self.body = body;
        // SAFETY: the event/caller lends its URL during preparation.
        let result = self.configure(unsafe { url.bytes() }, method);
        self.client.check(result);
        *out = Transport {
            leaves: board_http_leaves(),
            context: self,
            send,
            close,
            token_path: Span::default(),
        };
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_event_request(storage: *mut Exchange, _: usize) {
    // SAFETY: the caller provides an aligned slot of EXCHANGE_WORDS + 28.
    unsafe { storage.write(Exchange::default()) };
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_event_header(r: &mut Exchange, key: Span, value: Span) {
    // SAFETY: the application borrows a header name during its expansion.
    let key = unsafe { key.bytes() };
    // SAFETY: the expanded value is copied before the next expansion.
    let result = r
        .client
        .request
        .headers
        .field(key, unsafe { value.bytes() });
    r.client.check(result);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_event_prepare(
    r: &mut Exchange,
    url: Span,
    method: *const c_char,
    body: Span,
    dest: *const c_char,
    start: u32,
    timeout: u32,
    out: &mut Transport,
) -> bool {
    if expired(start, timeout) {
        return false;
    }
    r.start = start;
    r.timeout = timeout;
    // SAFETY: the event supplies a terminated method name.
    let method = unsafe { CStr::from_ptr(method) }.to_bytes();
    r.prepare(
        url,
        method,
        body,
        dest,
        if dest.is_null() { 8192 } else { 1024 * 1024 },
        out,
    );
    true
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_plugin_catalog_prepare(
    r: &mut Exchange,
    _session: Handle,
    url: Span,
    method: Span,
    body: Span,
    limit: usize,
    dest: *const c_char,
    out: &mut Transport,
) {
    // SAFETY: the catalog supplies the method bytes until prepare returns.
    r.prepare(url, unsafe { method.bytes() }, body, dest, limit, out);
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_event_release(storage: *mut Exchange) {
    // SAFETY: exactly one drop for each xp_event_request after response use.
    unsafe { ptr::drop_in_place(storage) };
}
