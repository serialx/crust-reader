//! A fetch owns its paths up to the last rename. A relay instead keeps
//! the headers alive just while the application serializes them.
extern crate alloc;
use super::super::http::{Board, allocate};
use super::{Fetch, Handle, Header, ReadOnly, Span, memory};
use alloc::boxed::Box;
use core::{
    ffi::{CStr, c_char},
    ptr,
};
use crust_board::http::{Buffer, Error, Request, Response, Result, Sink};
use crust_board::server::fetch::{self, Target};

#[derive(Default)]
struct Exchange {
    request: Request,
    // Either the destination and partial paths, or the verb and body.
    first: Buffer,
    second: Buffer,
    detail: Buffer,
    failed: bool,
}

impl Exchange {
    fn prepare(&mut self, field: u32, bytes: &[u8]) -> Result<()> {
        match field {
            0 => self.request.url.set(bytes),
            1 => {
                self.first.set(bytes)?;
                self.first.append(&[0])
            }
            2 => {
                self.second.set(
                    self.first
                        .bytes()
                        .strip_suffix(&[0])
                        .ok_or(Error::Invalid)?,
                )?;
                self.second.append(bytes)?;
                self.second.append(&[0])
            }
            _ => Err(Error::Invalid),
        }
    }

    fn relay(&mut self, url: &[u8], method: &[u8], body: &[u8]) -> Result<()> {
        const HEX: &[u8] = b"0123456789ABCDEF";
        for &b in url {
            if b.is_ascii_graphic() {
                self.request.url.append(&[b])?;
            } else {
                self.request.url.append(&[
                    b'%',
                    HEX[usize::from(b >> 4)],
                    HEX[usize::from(b & 15)],
                ])?;
            }
        }
        self.request.timeout = 30000;
        self.request.agent.set(b"CrossPoint")?;
        self.first.set(method)?;
        self.second.set(body)
    }

    fn check(&mut self, result: Result<()>) {
        if result == Err(Error::Memory) {
            memory();
        }
        self.failed |= result.is_err();
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_tls_new() -> *mut Exchange {
    allocate(Exchange::default())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_tls_delete(p: *mut Exchange) {
    if !p.is_null() {
        // SAFETY: the handler returns its sole ownership from xp_web_tls_new.
        drop(unsafe { Box::from_raw(p) });
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_tls_header(owner: &mut Exchange, h: Header) {
    let result = owner
        .request
        .headers
        .field(h.name.payload(), h.value.payload());
    owner.check(result);
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_fetch_prepare(owner: &mut Exchange, field: u32, bytes: Span) {
    let result = owner.prepare(field, bytes.payload());
    owner.check(result);
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_fetch_path(owner: &Exchange, index: u32) -> Span {
    if owner.failed {
        return Span {
            data: c"".as_ptr().cast(),
            len: 0,
        };
    }
    let path = match index {
        0 => return Span::from(owner.request.url.bytes()),
        1 => &owner.first,
        _ => &owner.second,
    };
    Span::from(path.bytes().strip_suffix(&[0]).unwrap_or_default())
}

#[repr(C)]
struct Callbacks {
    write: extern "C" fn(Handle, Span) -> bool,
    rewind: extern "C" fn(Handle) -> bool,
    poll: extern "C" fn(Handle) -> bool,
    timeout: u32,
    agent: [u8; 11],
}

struct File<'a>(Handle, &'a Callbacks);
impl Target for File<'_> {
    fn cancelled(&self) -> bool {
        (self.1.poll)(self.0)
    }
    fn write(&mut self, data: &[u8]) -> bool {
        (self.1.write)(self.0, Span::from(data))
    }
    fn rewind(&mut self) -> bool {
        (self.1.rewind)(self.0)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn xp_web_fetch_run(
    raw: *mut Exchange,
    offset: usize,
    method: *const c_char,
    body: Span,
    sink: Handle,
    cb: &Callbacks,
    resume: bool,
) -> Fetch {
    // SAFETY: the handler lends an exclusive exchange before callbacks start.
    let owner = unsafe { &mut *raw };
    let failed = Fetch {
        status: -1,
        ..Default::default()
    };
    if owner.failed {
        return failed;
    }
    // SAFETY: web/fetch.rs lends a terminated HTTP verb until this call returns.
    let method = unsafe { CStr::from_ptr(method) };
    let Ok(method) = method.to_str() else {
        return failed;
    };
    owner.request.timeout = cb.timeout;
    if owner
        .request
        .agent
        .set(cb.agent.strip_suffix(&[0]).unwrap_or(&cb.agent))
        .is_err()
    {
        memory();
        return failed;
    }
    // SAFETY: rewind may borrow a path through xp_web_fetch_path. All
    // exchange borrows are shared during the download.
    let request = unsafe { &(*raw).request };
    let result = fetch::download(
        &mut Board,
        request,
        &mut File(sink, cb),
        offset,
        method,
        body.payload(),
        resume,
    );
    // SAFETY: download ended and no callback retains a path.
    let owner = unsafe { &mut *raw };
    match result {
        Ok(data) => {
            owner.detail = data.error;
            Fetch {
                status: data.status,
                total: data.total,
                complete: data.complete,
                error: Span::from(owner.detail.bytes()),
            }
        }
        Err(e) => {
            owner.check(Err(e));
            failed
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn xp_web_relay_prepare(owner: &mut Exchange, url: Span, method: Span, body: Span) {
    let result = owner.relay(url.payload(), method.payload(), body.payload());
    owner.check(result);
}

#[repr(C)]
struct Head {
    status: i32,
    length: i32,
    headers: ReadOnly,
    count: usize,
    minor: u8,
}
type Push = extern "C" fn(Handle, *const Head, Span) -> bool;

struct Relay {
    minor: u8,
    sink: Handle,
    push: Push,
    sent: bool,
}
impl Relay {
    fn start(&mut self, reply: &Response) -> bool {
        if !self.sent {
            let f = reply.facts;
            let length = if f.known_length
                && reply
                    .field(b"transfer-encoding")
                    .is_none_or(<[u8]>::is_empty)
            {
                i32::try_from(f.length).unwrap_or(i32::MAX)
            } else {
                -1
            };
            let head = Head {
                status: f.status,
                length,
                headers: ptr::from_ref(reply).cast(),
                count: reply.fields().count(),
                minor: self.minor,
            };
            self.sent = (self.push)(self.sink, &head, Span::default());
        }
        self.sent
    }
}
impl Sink for Relay {
    fn chunk(&mut self, data: &[u8], reply: &Response) -> Result<()> {
        if self.start(reply) && (self.push)(self.sink, ptr::null(), Span::from(data)) {
            Ok(())
        } else {
            Err(Error::Aborted)
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_relay_header(reply: &Response, index: usize) -> Header {
    reply
        .fields()
        .nth(index)
        .map_or_else(Header::default, |(k, v)| Header {
            name: Span::from(k),
            value: Span::from(v),
        })
}
#[unsafe(no_mangle)]
extern "C" fn xp_web_relay_stream(
    owner: &mut Exchange,
    minor: u8,
    sink: Handle,
    push: Push,
) -> bool {
    if owner.failed {
        return false;
    }
    let Ok(method) = core::str::from_utf8(owner.first.bytes()) else {
        return false;
    };
    let mut relay = Relay {
        minor,
        sink,
        push,
        sent: false,
    };
    let mut response = Response::default();
    let result = owner.request.send(
        &mut Board,
        method,
        owner.second.bytes(),
        &mut relay,
        &mut response,
    );
    owner.check(result);
    result.is_ok() && relay.start(&response)
}
