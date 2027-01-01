//! Synchronisation owns one placement slot per exchange. Protocol, retry
//! policy and account selection remain in xp-ffi.
extern crate alloc;
use super::{
    Account, Header, Heap, ReadOnly, Reply, Span, c_char,
    http::{self, Board, Client},
};
use alloc::{boxed::Box, vec::Vec};
use core::{ffi::CStr, ptr};
use crust_board::http::{Buffer, Error, Result};

unsafe extern "C" {
    safe fn xp_ko_account() -> Account;
    safe fn board_ko_password() -> Span;
    fn board_ko_digest(out: *mut u8);
    fn xp_ko_custom(index: usize) -> Header;
}
fn heap() -> Heap {
    Heap {
        available: esp_alloc::HEAP.free(),
        largest: super::super::heap::heap_caps_get_largest_free_block(0),
    }
}
fn credential(basic: bool) -> Result<Vec<u8>> {
    let pass = board_ko_password();
    if basic {
        // SAFETY: the account is borrowed through the entire synchronous exchange.
        let user = unsafe { xp_ko_account().user.bytes() };
        // SAFETY: the password has the same lifetime as the account.
        return http::basic(user, unsafe { pass.bytes() });
    }
    let mut text = Vec::new();
    if pass.len != 0 {
        text.try_reserve_exact(33).map_err(|_| Error::Memory)?;
        text.resize(33, 0);
        // SAFETY: the guest writes a 32-digit digest and a terminator.
        unsafe { board_ko_digest(text.as_mut_ptr()) };
        text.truncate(32);
    }
    Ok(text)
}
fn header(client: &mut Client, name: &[u8], value: &[u8]) {
    let r = client.request.headers.field(name, value);
    client.check(r);
}
fn borrowed_header(client: &mut Client, key: Span, value: Span) {
    // SAFETY: guest header names live through this append.
    let key = unsafe { key.bytes() };
    // SAFETY: the immediately preceding account lookup retains this field value.
    header(client, key, unsafe { value.bytes() });
}
fn secret(client: &mut Client, key: &[u8], basic: bool) {
    let r = credential(basic).and_then(|s| client.request.headers.field(key, &s));
    client.check(r);
}
fn method_name<'a>(method: *const c_char) -> &'a str {
    // SAFETY: the application always passes a terminated static HTTP verb.
    unsafe { CStr::from_ptr(method) }
        .to_str()
        .unwrap_or_default()
}

#[derive(Default)]
struct Session {
    client: Client,
    url: Buffer,
    payload: Buffer,
    answer: Buffer,
    temporary: Vec<u8>,
}
const _: () = assert!(
    size_of::<Session>() <= 144 * size_of::<usize>()
        && align_of::<Session>() <= align_of::<usize>()
);
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_ko_open(slot: *mut Session) {
    // SAFETY: xp-ffi supplies a fresh, aligned 144-word placement slot.
    unsafe { slot.write(Session::default()) };
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_ko_close(slot: *mut Session) {
    // SAFETY: exactly one drop for each successfully emplaced session.
    unsafe { slot.drop_in_place() };
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_heap(_: &Session) -> Heap {
    heap()
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_secret(s: &mut Session, basic: bool) -> Span {
    match credential(basic) {
        Ok(value) => {
            s.temporary = value;
            Span::from(&s.temporary)
        }
        Err(e) => {
            s.client.check(Err(e));
            Span::default()
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_ko_url(s: &mut Session, part: Span) {
    // SAFETY: xp-ffi lends one URL segment until return.
    s.client.check(s.url.append(unsafe { part.bytes() }));
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_ko_body(s: &mut Session, part: Span) {
    // SAFETY: xp-ffi lends one payload segment until return.
    s.client.check(s.payload.append(unsafe { part.bytes() }));
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_begin(s: &mut Session) -> bool {
    let r = s.client.request.begin(s.url.bytes());
    s.client.check(r)
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_header(s: &mut Session, k: Span, v: Span) {
    borrowed_header(&mut s.client, k, v);
    s.temporary = Vec::new();
}
impl Session {
    fn send(&mut self, verb: &str) -> i32 {
        let c = &mut self.client;
        if c.error.is_some() {
            return -1;
        }
        let result = c.request.send(
            &mut Board,
            verb,
            self.payload.bytes(),
            &mut self.answer,
            &mut c.response,
        );
        c.check(result);
        status(c)
    }
}
fn status(c: &Client) -> i32 {
    if c.response.facts.status == 0 {
        -1
    } else {
        c.response.facts.status
    }
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_get(s: &mut Session) -> i32 {
    s.send("GET")
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_send(s: &mut Session, verb: *const c_char) -> i32 {
    s.send(method_name(verb))
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_response(s: &Session) -> Span {
    Span::from(s.answer.bytes())
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_end(s: &mut Session) {
    s.client = Client::default();
}
#[unsafe(no_mangle)]
extern "C" fn xp_ko_log(_: &Session, event: u32, value: i32, _: ReadOnly) {
    let label = match event {
        11 => {
            esp_println::println!("JSON parse failed");
            return;
        }
        7 => "Auth",
        8 => "Create user",
        9 => "Get progress",
        15 => "Update progress",
        _ => return,
    };
    esp_println::println!("{} response: {}", label, value);
}

#[unsafe(no_mangle)]
extern "C" fn xp_extension_heap(available: &mut usize, largest: &mut usize) {
    let h = heap();
    *available = h.available;
    *largest = h.largest;
}
#[unsafe(no_mangle)]
extern "C" fn xp_extension_open() -> *mut Client {
    http::allocate(Client::default())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_extension_close(c: *mut Client) {
    if !c.is_null() {
        // SAFETY: ownership passes back once, from xp_extension_open.
        drop(unsafe { Box::from_raw(c) });
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_extension_begin(c: &mut Client, url: Span) -> bool {
    // SAFETY: xp-ffi retains the URL until begin returns.
    let r = c.request.begin(unsafe { url.bytes() });
    c.check(r)
}
#[unsafe(no_mangle)]
extern "C" fn xp_extension_header(c: &mut Client, key: Span, value: Span) {
    borrowed_header(c, key, value)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_extension_credential(c: &mut Client, key: Span, basic: bool) {
    // SAFETY: xp-ffi owns the header name for the call.
    secret(c, unsafe { key.bytes() }, basic);
}
fn exchange(c: &mut Client, verb: *const c_char, buffer: &mut [u8], used: usize) -> Reply {
    if c.error.is_some() {
        return Reply {
            status: -1,
            ..Default::default()
        };
    }
    let result = c
        .request
        .in_place(&mut Board, method_name(verb), buffer, used, &mut c.response);
    let overflow = result == Err(Error::Storage);
    if let Err(Error::Memory) = result {
        c.check(Err(Error::Memory));
    }
    Reply {
        received: result.unwrap_or(0),
        status: status(c),
        complete: c.response.facts.complete,
        overflow,
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_extension_send(
    c: &mut Client,
    verb: *const c_char,
    bytes: *mut u8,
    used: usize,
    capacity: usize,
) -> Reply {
    // SAFETY: one exclusive scratch buffer, read fully before the first response byte.
    let data = unsafe { core::slice::from_raw_parts_mut(bytes, capacity) };
    exchange(c, verb, data, used)
}

const CLIPPING_BYTES: usize = 32 * 1024;
#[derive(Default)]
struct Clippings {
    client: Option<Box<Client>>,
    url: Buffer,
    data: Vec<u8>,
}
const _: () = assert!(
    size_of::<Clippings>() <= 16 * size_of::<usize>()
        && align_of::<Clippings>() <= align_of::<usize>()
);
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_open(slot: *mut Clippings, server: &mut Span) -> *mut u8 {
    // SAFETY: the caller supplies an aligned slot of 16 words, dropped even on failure.
    unsafe { slot.write(Clippings::default()) };
    // SAFETY: the freshly initialized slot has no other borrower.
    let s = unsafe { &mut *slot };
    let raw = http::allocate(Client::default());
    if raw.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: allocate returned a unique non-null owner with Box layout.
    s.client = Some(unsafe { Box::from_raw(raw) });
    if s.data.try_reserve_exact(CLIPPING_BYTES).is_err() {
        http::memory_error();
        return ptr::null_mut();
    }
    s.data.resize(CLIPPING_BYTES, 0);
    let h = heap();
    if h.available < 40000 || h.largest < 20000 {
        http::memory_error();
        return ptr::null_mut();
    }
    *server = xp_ko_account().server;
    s.data.as_mut_ptr()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_close(slot: *mut Clippings) {
    // SAFETY: the caller drops the initialized slot exactly once.
    unsafe { slot.drop_in_place() };
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_url(s: &mut Clippings, parts: *const Span, n: usize) {
    if n == 0 {
        return;
    }
    // SAFETY: xp-ffi supplies n valid text parts and retains them during this function.
    for part in unsafe { core::slice::from_raw_parts(parts, n) } {
        // SAFETY: each such part points to a readable byte string.
        let r = s.url.append(unsafe { part.bytes() });
        s.client.as_mut().unwrap().check(r);
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_begin(s: &mut Clippings, suffix: Span) -> bool {
    let c = s.client.as_mut().unwrap();
    let result = (|| {
        let mut url = Buffer::default();
        url.append(s.url.bytes())?;
        // SAFETY: the suffix is borrowed through begin.
        url.append(unsafe { suffix.bytes() })?;
        c.request.begin(url.bytes())
    })();
    c.check(result)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_custom(s: &mut Clippings, i: usize) -> Span {
    // SAFETY: i is bounded by the preceding xp_clip_headers count.
    let h = unsafe { xp_ko_custom(i) };
    if h.name.len != 0 {
        borrowed_header(s.client.as_mut().unwrap(), h.name, h.value);
    }
    h.name
}
#[unsafe(no_mangle)]
unsafe extern "C" fn xp_clip_auth(s: &mut Clippings, basic: bool) {
    let c = s.client.as_mut().unwrap();
    // SAFETY: the account remains borrowed throughout this transaction.
    header(c, b"x-auth-user", unsafe { xp_ko_account().user.bytes() });
    secret(c, b"x-auth-key", false);
    if basic {
        secret(c, b"Authorization", true);
    }
    header(c, b"Content-Type", b"application/json");
}
#[unsafe(no_mangle)]
extern "C" fn xp_clip_send(
    s: &mut Clippings,
    method: *const c_char,
    used: usize,
    received: &mut usize,
    complete: &mut bool,
) -> i32 {
    let r = exchange(s.client.as_mut().unwrap(), method, &mut s.data, used);
    *received = r.received;
    *complete = r.complete;
    r.status
}
#[unsafe(no_mangle)]
extern "C" fn xp_clip_log(_: *const c_char, status: i32, complete: bool) {
    esp_println::println!("Clipping sync HTTP {} (complete={})", status, complete);
}
