#[path = "web_wire/mod.rs"]
mod wire;
use wire::{websocket::*, *};

struct Source<'a>(&'a [u8], usize);
impl Input for Source<'_> {
    fn batch(&mut self) -> &[u8] {
        &self.0[..self.1.min(self.0.len())]
    }
    fn consume(&mut self, n: usize) {
        self.0 = &self.0[n..]
    }
    fn connected(&self) -> bool {
        true
    }
}
#[derive(Default)]
struct Probe {
    handled: usize,
    parts: Vec<(u8, usize, usize)>,
    events: Vec<Event>,
    output: Vec<u8>,
}
impl Handler for Probe {
    fn data(
        &mut self,
        r: &Request,
        p: Option<&Part<'_>>,
        stage: Stage,
        total: usize,
        bytes: &[u8],
    ) {
        assert_eq!(r.path, b"/upload");
        let part = p.unwrap();
        assert_eq!(
            (part.name, part.filename, part.mime),
            (
                b"f".as_slice(),
                b"test".as_slice(),
                b"text/plain".as_slice()
            )
        );
        self.parts.push((stage as u8, total, bytes.len()))
    }
    fn handle(&mut self, r: &Request) {
        assert_eq!(r.minor, 1);
        assert!(!r.redirect(false));
        self.handled += 1;
    }
}
impl Output for Probe {
    fn write(&mut self, b: &[u8]) -> Result<()> {
        self.output.extend_from_slice(b);
        Ok(())
    }
}
impl Events for Probe {
    fn digest(&self, key: &[u8], suffix: &[u8]) -> [u8; 20] {
        assert_eq!(key, b"dGhlIHNhbXBsZSBub25jZQ==");
        assert_eq!(suffix, b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        [
            0xb3, 0x7a, 0x4f, 0x2c, 0xc0, 0x62, 0x4f, 0x16, 0x90, 0xf6, 0x46, 0x06, 0xcf, 0x38,
            0x59, 0x45, 0xb2, 0xbe, 0xc4, 0xea,
        ]
    }
    fn event(&mut self, event: Event, _: &[u8], _: &mut impl Output) -> Result<()> {
        self.events.push(event);
        Ok(())
    }
}

#[test]
fn wait_then_close_one_request() {
    let mut input = Source(b"GET / HTTP/1.1\r\n\r\nGET /next HTTP/1.1\r\n\r\n", 1);
    let mut handler = Probe::default();
    assert_eq!(
        pump(&mut input, &mut handler, WAIT_MS, false),
        Disposition::Wait
    );
    assert_eq!(
        pump(&mut input, &mut handler, WAIT_MS + 1, false),
        Disposition::Close(Err(Error::Timeout))
    );
    assert_eq!(
        pump(&mut input, &mut handler, 0, true),
        Disposition::Close(Ok(()))
    );
    assert_eq!(handler.handled, 1);
    assert!(input.0.starts_with(b"GET /next"));
}

#[test]
fn bounds_reject_before_final_dispatch() {
    for (s, error) in [
        (
            format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(8192)),
            Error::Limit,
        ),
        (
            format!(
                "GET / HTTP/1.1\r\nHost: {}\r\nIf: xx\r\n\r\n",
                "a".repeat(8192)
            ),
            Error::Limit,
        ),
        (
            format!("POST /upload HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(8192)),
            Error::BadUpload,
        ),
        (
            format!(
                "POST /move HTTP/1.1\r\nContent-Length: 73729\r\n\r\n{}",
                "a".repeat(73729)
            ),
            Error::Limit,
        ),
        (
            format!("GET /?{} HTTP/1.1\r\n\r\n", "x=y&".repeat(65)),
            Error::Limit,
        ),
    ] {
        let mut h = Probe::default();
        assert_eq!(
            pump(&mut Source(s.as_bytes(), 57), &mut h, 0, true),
            Disposition::Close(Err(error))
        );
        assert_eq!(h.handled, 0);
    }
    assert_eq!(
        response::BAD_UPLOAD,
        b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    assert_eq!(
        response::LENGTH_REQUIRED,
        b"HTTP/1.1 411 Length Required\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn one_byte_reads_keep_only_complete_chunks_on_abort() {
    for ok in [false, true] {
        let request=format!("POST /upload HTTP/1.1\r\nContent-Type: multipart/form-data; boundary=b\r\n\r\n--b\r\nContent-Disposition: form-data; name=\"f\"; filename=\"test\"\r\n\r\n{}\r\n--b{}","x".repeat(1437),if ok{"--\r\n"}else{"-!"});
        let mut h = Probe::default();
        let result = pump(&mut Source(request.as_bytes(), 1), &mut h, 0, true);
        assert_eq!(h.parts[..2], [(0, 0, 0), (1, 0, 1436)]);
        if ok {
            assert_eq!(result, Disposition::Close(Ok(())));
            assert_eq!(h.parts[2..], [(1, 1436, 1), (2, 1437, 1)]);
            assert_eq!(h.handled, 1)
        } else {
            assert_eq!(result, Disposition::Close(Err(Error::BadUpload)));
            assert_eq!(h.parts[2..], [(3, 1436, 1)]);
            assert_eq!(h.handled, 0)
        }
    }
}

#[test]
fn response_rejects_embedded_newline_and_terminates_chunks_once() {
    let mut out = Probe::default();
    let mut w = response::Writer::start(
        &mut out,
        1,
        207,
        b"text/xml",
        &[(b"X", b"bad\nfield"), (b"DAV", b"1")],
        None,
    )
    .unwrap();
    w.content(b"1234567890").unwrap();
    w.content(b"").unwrap();
    w.finish().unwrap();
    assert_eq!(out.output,b"HTTP/1.1 207 \r\nContent-Type: text/xml\r\nDAV: 1\r\nAccept-Ranges: none\r\nTransfer-Encoding: chunked\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: *\r\nAccess-Control-Allow-Headers: *\r\nConnection: close\r\n\r\na\r\n1234567890\r\n0\r\n\r\n");
}

#[test]
fn handshake_ping_text_and_slot_reuse_across_clock_wrap() {
    let mut clients: [Client; CLIENTS] = Default::default();
    let now = u32::MAX - 100;
    assert_eq!(admit(&mut clients, now), Some(0));
    assert_eq!(admit(&mut clients, now), Some(1));
    assert_eq!(admit(&mut clients, now), None);
    let mut source=Source(b"GET / HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",1);
    let mut out = Probe::default();
    let mut events = Probe::default();
    while !source.0.is_empty() {
        clients[0]
            .pump(now, true, &mut source, &mut out, &mut events)
            .unwrap()
    }
    assert!(out
        .output
        .ends_with(b"Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n\x89\x00"));
    text(&mut out, b"DONE").unwrap();
    assert!(out.output.ends_with(b"\x81\x04DONE"));
    clients[0]
        .pump(
            now.wrapping_add(IDLE_MS + 1),
            false,
            &mut source,
            &mut out,
            &mut events,
        )
        .unwrap();
    assert_eq!(events.events, [Event::Connect, Event::Disconnect]);
    assert_eq!(admit(&mut clients, 0), Some(0));
}

#[test]
fn short_header_write_stops_the_response() {
    struct Short;
    impl Output for Short {
        fn write(&mut self, _: &[u8]) -> Result<()> {
            Err(Error::Stalled)
        }
    }
    assert!(matches!(
        response::Writer::start(&mut Short, 1, 200, b"text/plain", &[], Some(42)),
        Err(Error::Stalled)
    ));
}

// Exercise actual try_reserve failures on just this test thread. The callback
// below does not allocate, so failures can only come from the parser.
mod allocation {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {static LEFT:Cell<Option<usize>>=const{Cell::new(None)};}
    struct Gate;
    fn reject() -> bool {
        LEFT.with(|n| match n.get() {
            Some(0) => {
                n.set(None);
                true
            }
            Some(i) => {
                n.set(Some(i - 1));
                false
            }
            None => false,
        })
    }
    // SAFETY: The system allocator owns every successful allocation. Rejecting
    // realloc leaves the old allocation live. The counter itself never allocates.
    unsafe impl GlobalAlloc for Gate {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if reject() {
                core::ptr::null_mut()
            } else {
                unsafe { System.alloc(l) }
            }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            if reject() {
                core::ptr::null_mut()
            } else {
                unsafe { System.realloc(p, l, n) }
            }
        }
    }
    #[global_allocator]
    static ALLOCATOR: Gate = Gate;
    struct Calls(bool);
    impl Handler for Calls {
        fn data(&mut self, _: &Request, _: Option<&Part<'_>>, _: Stage, _: usize, _: &[u8]) {}
        fn handle(&mut self, _: &Request) {
            self.0 = true;
        }
    }
    #[test]
    fn every_reservation_can_fail_without_final_dispatch() {
        for bytes in [
            b"POST /move?x=y HTTP/1.1\r\nHost: host\r\nIf: a\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 3\r\n\r\na=b".as_slice(),
            b"POST /upload?x=y HTTP/1.1\r\nContent-Type: multipart/form-data; boundary=b\r\n\r\n--b\r\nContent-Disposition: form-data; name=\"a\"; filename=\"b\"\r\n\r\nx\r\n--b--\r\n",
            b"PUT /book.epub HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc"
        ]{
            for i in 0..100{
                let mut h=Calls(false);
                LEFT.with(|v|v.set(Some(i)));
                let result=pump(&mut Source(bytes,3),&mut h,0,true);
                LEFT.with(|v|v.set(None));
                if result==Disposition::Close(Ok(())){assert!(h.0&&i>0);break}
                assert!(matches!(result,Disposition::Close(Err(Error::Limit|Error::BadUpload))));
                assert!(!h.0&&i<99);
            }
        }
    }
}
