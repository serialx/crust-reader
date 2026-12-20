//! Zero-allocation socket and handler probes for session ownership and peaks.
#![allow(dead_code)]
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
use wire::{session::*, websocket::*, *};
#[path = "../src/web_wire/mod.rs"]
mod wire;

#[derive(Clone, Copy, Default, Debug)]
struct Counts {
    calls: usize,
    peak: usize,
    largest: usize,
    live: usize,
    fail: usize,
    refused: bool,
}
thread_local! {static COUNT:Cell<Option<Counts>>=const{Cell::new(None)};}
fn reserve(n: usize) -> bool {
    COUNT.with(|c| {
        let Some(mut s) = c.get() else { return true };
        s.calls += 1;
        let deny = s.calls == s.fail;
        s.refused |= deny;
        if !deny {
            s.live += n;
            s.peak = s.peak.max(s.live);
            s.largest = s.largest.max(n)
        }
        c.set(Some(s));
        !deny
    })
}
fn free(n: usize) {
    COUNT.with(|c| {
        if let Some(mut s) = c.get() {
            s.live -= n;
            c.set(Some(s))
        }
    })
}
struct Meter;
// SAFETY: Only System owns allocations. A rejected realloc leaves the old
// block live. Count both blocks until System reports success.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !reserve(l.size()) {
            return core::ptr::null_mut();
        }
        let p = unsafe { System.alloc(l) };
        if p.is_null() {
            free(l.size())
        }
        p
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if !reserve(n) {
            return core::ptr::null_mut();
        }
        let p = unsafe { System.realloc(p, l, n) };
        free(if p.is_null() { n } else { l.size() });
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        free(l.size());
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static METER: Meter = Meter;

#[derive(Clone, Copy)]
struct Capture([u8; 96]);
impl Default for Capture {
    fn default() -> Self {
        Self([0; 96])
    }
}
#[derive(Default)]
struct Net<'a> {
    clock: Cell<u32>,
    http: Cell<&'a [u8]>,
    ws: Cell<&'a [u8]>,
    accepted: Cell<u8>,
    live: Cell<u8>,
    fail_port: Cell<u16>,
    stall: bool,
    paused: Cell<usize>,
    unblock: u32,
    log: Cell<u64>,
    sent: Cell<usize>,
    response: Cell<Capture>,
    response_len: Cell<usize>,
}
impl<'a> Net<'a> {
    fn buf(&self, f: i32) -> &Cell<&'a [u8]> {
        if f == 0 {
            &self.http
        } else {
            &self.ws
        }
    }
    fn open(&self, f: i32) -> Io<i32> {
        assert_eq!(self.live.get() & (1 << f), 0);
        self.live.set(self.live.get() | (1 << f));
        self.mark(f as u64);
        Ok(f)
    }
    fn mark(&self, n: u64) {
        self.log.set(self.log.get() << 4 | n)
    }
}
impl Clock for Net<'_> {
    fn now(&self) -> u32 {
        self.clock.get()
    }
    fn delay(&self, n: u32) {
        if n == 20 || n == 10 {
            self.mark(n as u64 / 10)
        }
        self.clock.set(self.now().wrapping_add(n))
    }
    fn yield_task(&self) {}
}
impl Sockets for Net<'_> {
    type Handle = i32;
    type Peer = u16;
    fn readable(&self, f: i32) -> Io<bool> {
        Ok(self.available(f)? > 0)
    }
    fn shutdown(&self, _: i32) -> Io<()> {
        Ok(())
    }
    fn listen(&self, p: u16) -> Io<i32> {
        if self.fail_port.get() == p {
            return Err(Fault::Failed);
        }
        self.open(if p == 80 { 2 } else { 3 })
    }
    fn accept(&self, l: i32, no_delay: bool) -> Io<i32> {
        assert_eq!(no_delay, l == 2);
        let f = l - 2;
        if self.accepted.get() & (1 << f) != 0 || self.buf(f).get().is_empty() {
            return Err(Fault::Again);
        }
        self.accepted.set(self.accepted.get() | (1 << f));
        self.open(f)
    }
    fn no_delay(&self, f: i32) -> Io<()> {
        assert_eq!(f, 1);
        Ok(())
    }
    fn connected(&self, f: i32) -> bool {
        self.live.get() & (1 << f) != 0
    }
    fn available(&self, f: i32) -> Io<usize> {
        let n = self.buf(f).get().len();
        Ok(if self.now() < self.unblock {
            n.saturating_sub(self.paused.get())
        } else {
            n
        })
    }
    fn receive(&self, f: i32, b: &mut [u8]) -> Io<usize> {
        let n = b.len().min(self.available(f)?);
        if n == 0 {
            return Err(Fault::Again);
        }
        let src = self.buf(f);
        let (part, rest) = src.get().split_at(n);
        b[..n].copy_from_slice(part);
        src.set(rest);
        Ok(n)
    }
    fn send(&self, _: i32, b: &[u8]) -> Io<usize> {
        if self.stall {
            Err(Fault::Again)
        } else {
            let mut out = self.response.get();
            let used = self.response_len.get();
            let n = b.len().min(out.0.len() - used);
            if n != 0 {
                out.0[used..used + n].copy_from_slice(&b[..n]);
                self.response.set(out);
                self.response_len.set(used + n);
            }
            self.sent.set(self.sent.get() + b.len());
            Ok(b.len())
        }
    }
    fn close(&self, f: i32) {
        assert!(self.connected(f));
        self.mark(f as u64 + 8);
        self.live.set(self.live.get() & !(1 << f))
    }
    fn udp(&self, p: u16) -> Io<i32> {
        if self.fail_port.get() == p {
            return Err(Fault::Failed);
        }
        self.open(4)
    }
    fn receive_from(&self, _: i32, _: &mut [u8], _: &mut u16) -> Io<usize> {
        Err(Fault::Again)
    }
    fn send_to(&self, _: i32, _: &[u8], _: &u16) -> Io<usize> {
        unreachable!()
    }
}
#[derive(Default)]
struct Probe {
    dispatch: usize,
    plain: usize,
    failed: usize,
    parts: u32,
    events: u64,
    active: bool,
    aborted: bool,
    cancel_write: bool,
}
impl Handler for Probe {
    fn ending(&mut self, connected: bool) {
        if self.cancel_write {
            assert!(!connected);
        }
    }
    fn cancelled(&self) -> bool {
        self.cancel_write && self.parts & 15 == 2
    }
    fn data(&mut self, _: &Request, _: Option<&Part<'_>>, s: Stage, _: usize, _: &[u8]) {
        self.parts = self.parts << 4 | (s as u32 + 1)
    }
}
impl Probe {
    fn handle(&mut self, r: &Request) {
        self.dispatch += 1;
        self.plain = r.arg(b"plain").map_or(0, <[u8]>::len)
    }
}
impl Events for Probe {
    fn digest(&self, _: &[u8], _: &[u8]) -> [u8; 20] {
        [0; 20]
    }
    fn event(&mut self, e: Event, _: &[u8], _: &mut impl Output) -> Result<()> {
        self.events = self.events << 4 | (e as u64 + 1);
        Ok(())
    }
}
impl Service for Probe {
    fn dispatch<S: Sockets>(&mut self, r: Request, _: bool, out: &mut Http<'_, S>) -> Result<()> {
        self.handle(&r);
        if r.route == Route::Application(Application::Relay) {
            drop(r);
            out.write(b"header")?;
            out.suspend(self)?;
            assert!(out.connected());
            COUNT.with(|c| assert_eq!(c.get().unwrap().live, 0));
            let resumed = out.resume();
            out.write(b"data")?;
            return resumed.map_err(|_| Error::Limit);
        }
        response::Writer::start(out, r.minor, 200, b"text/plain", &[], Some(0))?.finish()
    }
    fn select_client(&mut self, id: usize) {
        assert_eq!(id, 0)
    }
    fn active(&self) -> bool {
        self.active
    }
    fn file_open(&self) -> bool {
        self.active
    }
    fn abort(&mut self) {
        assert!(!self.aborted);
        self.aborted = true;
        self.active = false
    }
    fn hostname(&self) -> &[u8] {
        b""
    }
    fn failure(&mut self, _: Error) {
        self.failed += 1
    }
}
fn execute(io: &Net) -> Probe {
    let mut s = Session::default();
    let mut a = Probe::default();
    s.start(io, false).unwrap();
    for _ in 0..10 {
        s.pump(io, &mut a);
        if io.ws.get().is_empty() || !io.connected(1) {
            break;
        }
    }
    s.stop(io, &mut a);
    assert_eq!(io.live.get(), 0);
    a
}
fn post(path: &str, t: &str, payload: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nContent-Type: {t}\r\nContent-Length: {}\r\n\r\n{payload}",
        payload.len()
    )
}
const HELLO:&[u8]=b"GET / HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
fn binary(n: usize) -> Vec<u8> {
    let mut b = HELLO.to_vec();
    if n == 0 {
        b.extend([130, 128, 0, 0, 0, 0])
    } else {
        b.extend([130, 254]);
        b.extend((n as u16).to_be_bytes());
        b.extend([0; 4]);
        b.resize(b.len() + n, 1)
    }
    b
}
const FILE: &str =
    "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\nx\r\n--b";
const MIME: &str = "multipart/form-data; boundary=b";
#[test]
fn bounded_requests() {
    let line = format!("GET /?{} HTTP/1.1\r\n\r\n", "x".repeat(8192));
    for request in [
        line.as_bytes(),
        b"GET / HTTP/1.1\r\nHost: x",
        b"GET / HTTP/1.1\r\nno colon\r\n\r\n",
        b"POST /move HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        b"PUT /x HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nabc",
        b"GET /bad%GG HTTP/1.1\r\n\r\n",
    ] {
        let a = execute(&Net {
            http: Cell::new(request),
            ..Default::default()
        });
        assert_eq!((a.dispatch, a.parts), (0, 0));
    }
    let bad = post("/api/fonts/upload", MIME, &format!("{FILE}-!\r\n"));
    let a = execute(&Net {
        http: Cell::new(bad.as_bytes()),
        ..Default::default()
    });
    assert_eq!((a.dispatch, a.parts), (0, 0x14));
    let late = post(
        "/api/fonts/upload",
        MIME,
        "--b\r\nContent-Disposition: form-data; name=\"x\"\r\n\r\nvalue\r\n--b--\r\n",
    );
    let io = Net {
        http: Cell::new(late.as_bytes()),
        paused: Cell::new(7),
        unblock: 16000,
        ..Default::default()
    };
    assert_eq!(execute(&io).dispatch, 0);
    assert_eq!(io.now(), 5030);
    let io = Net {
        http: Cell::new(b"POST /move HTTP/1.1\r\nContent-Length: 1\r\n\r\naGET / HTTP/1.1\r\n\r\n"),
        ..Default::default()
    };
    let a = execute(&io);
    assert_eq!((a.dispatch, a.plain), (1, 1));
    assert_eq!(io.http.get(), b"GET / HTTP/1.1\r\n\r\n");
    let io = Net {
        http: Cell::new(b"GET / HTTP/1.1\r\n\r\n"),
        stall: true,
        ..Default::default()
    };
    assert_eq!(execute(&io).failed, 1);
    assert_eq!(io.now(), 10030);
}

#[test]
fn chunked_bodies_are_refused_with_411() {
    for request in [
        b"POST /api/settings HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n"
            .as_slice(),
        b"PUT /book.epub HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n"
            .as_slice(),
        b"PUT /book.epub HTTP/1.1\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n"
            .as_slice(),
        b"POST /api/settings HTTP/1.1\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n3\r\nabc\r\n0\r\n\r\n"
            .as_slice(),
    ] {
        let io = Net {
            http: Cell::new(request),
            ..Default::default()
        };
        let a = execute(&io);
        assert_eq!((a.dispatch, a.parts), (0, 0));
        assert_eq!(
            &io.response.get().0[..io.response_len.get()],
            response::LENGTH_REQUIRED
        );
    }
    let normal = b"PUT /book.epub HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc";
    let io = Net {
        http: Cell::new(normal),
        ..Default::default()
    };
    let a = execute(&io);
    assert_eq!((a.dispatch, a.parts), (1, 0x123));
    assert!(io.response.get().0[..io.response_len.get()].starts_with(b"HTTP/1.1 200 OK\r\n"));
}

#[test]
fn rollback_suspend_restart_and_stop() {
    let io = Net::default();
    let mut s = Session::default();
    let mut a = Probe::default();
    for port in [80, 81] {
        io.fail_port.set(port);
        assert!(s.start(&io, false).is_err());
        assert!(!s.running());
        assert_eq!(io.live.get(), 0)
    }
    io.log.set(0);
    io.fail_port.set(0);
    s.start(&io, true).unwrap();
    assert_eq!(io.log.get(), 0x234);
    s.suspend(&io, &mut a);
    assert_eq!(io.live.get(), 4);
    io.fail_port.set(81);
    assert!(s.resume(&io).is_err());
    assert_eq!(io.live.get(), 20);
    io.fail_port.set(0);
    s.resume(&io).unwrap();
    a.active = true;
    s.suspend(&io, &mut a);
    assert_eq!(io.live.get(), 12);
    s.resume(&io).unwrap();
    io.log.set(0);
    s.stop(&io, &mut a);
    s.stop(&io, &mut a);
    assert_eq!(io.log.get(), 0xbc2a1);
    assert!(a.aborted);
    assert_eq!(io.live.get(), 0);
}
struct Source<'a>(&'a [u8]);
impl Input for Source<'_> {
    fn batch(&mut self) -> &[u8] {
        self.0
    }
    fn consume(&mut self, n: usize) {
        self.0 = &self.0[n..]
    }
    fn connected(&self) -> bool {
        true
    }
}
impl Output for Probe {
    fn write(&mut self, _: &[u8]) -> Result<()> {
        Ok(())
    }
}

fn measure(http: &[u8], ws: &[u8], session: bool, fail: usize) -> Counts {
    COUNT.with(|c| {
        c.set(Some(Counts {
            fail,
            ..Default::default()
        }))
    });
    if session {
        let io = Net {
            http: Cell::new(http),
            ws: Cell::new(ws),
            ..Default::default()
        };
        let app = execute(&io);
        if !http.is_empty() {
            assert_eq!(app.dispatch, usize::from(fail == 0))
        }
    } else {
        let mut a = Probe::default();
        if !http.is_empty() {
            parse(&mut Source(http), &mut a).unwrap();
        }
        let mut clients = Default::default();
        admit(&mut clients, 0);
        let mut input = Source(ws);
        while !input.0.is_empty() {
            clients[0]
                .pump(0, true, &mut input, &mut Probe::default(), &mut a)
                .unwrap()
        }
    }
    let s = COUNT.with(|c| c.take().unwrap());
    assert_eq!(s.live, 0);
    assert_eq!(s.refused, fail != 0);
    assert!(s.peak + 4096 <= 161180);
    s
}
#[test]
fn allocation_sweep() {
    let report = |name: &str, http: &[u8], ws: &[u8]| {
        let core = measure(http, ws, false, 0);
        let full = measure(http, ws, true, 0);
        assert!(full.peak <= core.peak + 1436);
        assert!(full.calls <= core.calls + 1);
        for n in 1..=full.calls {
            measure(http, ws, true, n);
        }
        println!(
            "{name} calls {} -> {}, peak {} -> {}, largest {}",
            core.calls, full.calls, core.peak, full.peak, full.largest
        );
    };
    report("root", b"GET / HTTP/1.1\r\n\r\n", &[]);
    report(
        "query",
        b"GET /api/files?a=b&c=d HTTP/1.1\r\nHost: h\r\n\r\n",
        &[],
    );
    let put = format!(
        "PUT /book.epub HTTP/1.1\r\nContent-Length: 65536\r\n\r\n{}",
        "x".repeat(65536)
    );
    report("put", put.as_bytes(), &[]);
    for path in ["/upload", "/api/fonts/upload"] {
        report(
            path,
            post(path, MIME, &format!("{FILE}--\r\n")).as_bytes(),
            &[],
        )
    }
    report(
        "form",
        post(
            "/move",
            "application/x-www-form-urlencoded",
            &format!("a={}", "a".repeat(32766)),
        )
        .as_bytes(),
        &[],
    );
    report(
        "json",
        post(
            "/api/crypto",
            "application/json",
            &format!("{{\"data\":\"{}\"}}", "x".repeat(65536)),
        )
        .as_bytes(),
        &[],
    );
    for n in [0, 4096, 15360] {
        report(&format!("ws-{n}"), &[], &binary(n))
    }
}

#[test]
fn rejected_inputs_release_all_storage() {
    let long = "x".repeat(8193);
    let headers = format!("GET / HTTP/1.1\r\nHost: {long}\r\n\r\n");
    let url = format!("GET /{long} HTTP/1.1\r\n");
    let too_big = binary(15361);
    let bad_mask = [HELLO, &[130, 1, 1]].concat();
    for (http, ws) in [
        (headers.as_bytes(), url.as_bytes()),
        (
            b"POST / HTTP/1.1\r\nContent-Length: 73729\r\n\r\n",
            too_big.as_slice(),
        ),
        (b"GET /bad% HTTP/1.1\r\n\r\n", bad_mask.as_slice()),
    ] {
        COUNT.with(|c| c.set(Some(Counts::default())));
        let a = execute(&Net {
            http: Cell::new(http),
            ws: Cell::new(ws),
            ..Default::default()
        });
        let s = COUNT.with(|c| c.take().unwrap());
        assert_eq!(s.live, 0);
        assert!(s.peak + 4096 <= 161180);
        assert_eq!((a.dispatch, a.parts), (0, 0));
        // Either a failed handshake, or a connected client with no payload event.
        assert!(matches!(a.events, 1 | 0x21));
        println!("rejected calls {}, peak {}", s.calls, s.peak);
    }
}

#[test]
fn body_boundary_is_independent_of_tcp_splits() {
    // The next request must survive the first parse byte-for-byte, even
    // when an entire pipeline is available in a single receive.
    struct Split<'a> {
        bytes: &'a [u8],
        first: usize,
    }
    impl Input for Split<'_> {
        fn batch(&mut self) -> &[u8] {
            if self.first == 0 {
                self.bytes
            } else {
                &self.bytes[..self.first]
            }
        }
        fn consume(&mut self, n: usize) {
            self.bytes = &self.bytes[n..];
            self.first = self.first.saturating_sub(n);
        }
        fn connected(&self) -> bool {
            true
        }
    }
    let next = "GET / HTTP/1.1\r\n\r\n";
    for (mime, body, parts) in [
        ("application/json", r#"{"value":"a+b"}"#.to_owned(), 0),
        (
            "application/x-www-form-urlencoded",
            "name=a%20b&name=c".to_owned(),
            0,
        ),
        (MIME, format!("{FILE}--\r\n"), 0x123),
    ] {
        let message = format!("{}{next}", post("/upload?path=%2FBooks", mime, &body));
        for first in 0..=message.len() {
            let mut input = Split {
                bytes: message.as_bytes(),
                first,
            };
            let mut app = Probe::default();
            let req = parse(&mut input, &mut app).unwrap();
            assert_eq!(req.arg(b"path"), Some(b"/Books".as_slice()));
            if mime == "application/json" {
                assert_eq!(req.arg(b"plain"), Some(body.as_bytes()));
            } else if parts == 0 {
                assert_eq!(req.arg(b"name"), Some(b"a b".as_slice()));
            }
            assert_eq!(app.parts, parts);
            assert_eq!(input.bytes, next.as_bytes());
        }
    }
}

#[test]
fn abort_only_the_unfinished_part() {
    for path in ["/upload", "/api/plugin-fs", "/api/fonts/upload"] {
        let body = format!("{FILE}\r\n{}-!", &FILE[5..]);
        let input = post(path, MIME, &body);
        let app = execute(&Net {
            http: Cell::new(input.as_bytes()),
            ..Default::default()
        });
        assert_eq!((app.dispatch, app.parts), (0, 0x12314));
    }
}

#[test]
fn release_request_and_stage_inside_dispatch() {
    let input = post("/api/relay", "application/json", "{}");
    for (active, failed, expected) in [
        (false, false, 0x2340bc348),
        (false, true, 0x2340bc48),
        (true, false, 0x2340c48),
    ] {
        let io = Net {
            http: Cell::new(input.as_bytes()),
            ..Default::default()
        };
        let mut session = Session::default();
        let mut app = Probe {
            active,
            ..Default::default()
        };
        session.start(&io, false).unwrap();
        if failed {
            io.fail_port.set(81)
        }
        COUNT.with(|c| c.set(Some(Counts::default())));
        session.pump(&io, &mut app);
        assert_eq!(COUNT.with(|c| c.take()).unwrap().live, 0);
        assert_eq!(io.sent.get(), 10);
        assert_eq!(app.failed, usize::from(failed));
        assert_eq!(io.log.get(), expected);
        session.stop(&io, &mut app);
        assert_eq!(io.live.get(), 0);
    }
}

#[test]
fn handler_replies_are_single_and_streamed() {
    #[derive(Default)]
    struct Wire(Vec<u8>, bool);
    impl Output for Wire {
        fn write(&mut self, bytes: &[u8]) -> Result<()> {
            if self.1 {
                return Err(Error::Stalled);
            }
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }
    for minor in 0..=1 {
        for known in [true, false] {
            let mut reply = response::Reply::default();
            let mut out = Wire::default();
            reply.header(b"ETag", &Vec::from(b"tag"));
            reply.length(if known { 5 } else { usize::MAX });
            reply.send(&mut out, minor, 200, b"text/plain", b"");
            assert!(out.0.ends_with(b"\r\n\r\n"));
            assert!(out.0.windows(11).any(|s| s == b"ETag: tag\r\n"));
            let head = out.0.len();
            reply.content(&mut out, b"ab").unwrap();
            reply.memory_error(); // A late failure must not send another head.
            reply.send(&mut out, minor, 500, b"text/plain", b"duplicate");
            reply.content(&mut out, b"c\0d").unwrap();
            reply.content(&mut out, b"").unwrap();
            reply.finish(&mut out).unwrap();
            let expected: &[u8] = if known || minor == 0 {
                b"abc\0d"
            } else {
                b"2\r\nab\r\n3\r\nc\0d\r\n0\r\n\r\n"
            };
            assert_eq!(&out.0[head..], expected);
        }
    }
    let mut reply = response::Reply::default();
    let mut out = Wire::default();
    reply.header(b"Content-Encoding", b"gzip");
    reply.memory_error();
    reply.send(&mut out, 1, 200, b"application/json", b"{}");
    reply.finish(&mut out).unwrap();
    assert!(out.0.starts_with(b"HTTP/1.1 503 "));
    assert!(out.0.ends_with(b"Out of memory"));
    assert!(!out.0.windows(4).any(|bytes| bytes == b"gzip"));

    let mut reply = response::Reply::default();
    let mut out = Wire::default();
    reply.length(usize::MAX);
    reply.send(&mut out, 1, 200, b"text/plain", b"");
    let n = out.0.len();
    out.1 = true;
    assert_eq!(reply.content(&mut out, b"a"), Err(Error::Stalled));
    out.1 = false;
    assert_eq!(reply.finish(&mut out), Err(Error::Stalled));
    assert_eq!(out.0.len(), n);
}

#[test]
fn cancel_on_the_last_write_never_commits_a_partial_upload() {
    for path in ["/upload", "/api/fonts/upload"] {
        for data in ["", &"x".repeat(3000)] {
            let body = format!("{}--\r\n", FILE.replace("x", data));
            let input = post(path, MIME, &body);
            let io = Net {
                http: Cell::new(input.as_bytes()),
                ..Default::default()
            };
            let mut session = Session::default();
            let mut app = Probe {
                cancel_write: true,
                ..Default::default()
            };
            session.start(&io, false).unwrap();
            session.pump(&io, &mut app);
            assert_eq!(
                (app.parts, app.dispatch, io.sent.get()),
                (if data.is_empty() { 0x1234 } else { 0x124 }, 0, 0)
            );
            session.stop(&io, &mut app);
            assert_eq!(io.live.get(), 0);
        }
    }
}
