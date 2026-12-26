#![forbid(unsafe_code)]
//! Single-loop owner. The activity supplies network guards, application state
//! and a clock. No listener or accepted socket escapes this session.
use super::*;
use websocket::{Client, Events, CLIENTS};

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Again,
    Disconnected,
    Failed,
}
pub type Io<T> = core::result::Result<T, Fault>;

/// Diagnostics at the original resource acquisition and release boundaries.
#[derive(Clone, Copy)]
pub enum Phase {
    StartWs,
    WsStarted,
    Discovery(bool),
    WsStopping,
    WsStopped,
    HttpStopped,
    Suspended,
    RestartFailed,
    Resumed,
}

pub trait Clock {
    fn phase(&self, _phase: Phase) {}
    fn now(&self) -> u32;
    fn delay(&self, ms: u32);
    fn yield_task(&self);
}

/// A call never waits for progress. The loop owner performs timed retries.
/// Handles are borrowed until close. No implementation retains a buffer.
pub trait Sockets: Clock {
    type Handle: Copy;
    type Peer: Default;
    fn readable(&self, socket: Self::Handle) -> Io<bool>;
    /// Serialized SD-to-socket copy on platforms with a native stream.
    fn copy_file(&self, _socket: Self::Handle, _path: &core::ffi::CStr) -> bool {
        false
    }
    fn shutdown(&self, socket: Self::Handle) -> Io<()>;
    fn listen(&self, port: u16) -> Io<Self::Handle>;
    fn accept(&self, listener: Self::Handle, no_delay: bool) -> Io<Self::Handle>;
    fn no_delay(&self, socket: Self::Handle) -> Io<()>;
    fn connected(&self, socket: Self::Handle) -> bool;
    fn available(&self, socket: Self::Handle) -> Io<usize>;
    fn receive(&self, socket: Self::Handle, data: &mut [u8]) -> Io<usize>;
    fn send(&self, socket: Self::Handle, data: &[u8]) -> Io<usize>;
    fn close(&self, socket: Self::Handle);
    fn udp(&self, port: u16) -> Io<Self::Handle>;
    fn receive_from(
        &self,
        socket: Self::Handle,
        data: &mut [u8],
        peer: &mut Self::Peer,
    ) -> Io<usize>;
    fn send_to(&self, socket: Self::Handle, data: &[u8], peer: &Self::Peer) -> Io<usize>;
}

pub trait Service: Handler + Events {
    fn dispatch<S: Sockets>(&mut self, req: Request, ap: bool, out: &mut Http<'_, S>)
        -> Result<()>;
    fn select_client(&mut self, id: usize);
    fn active(&self) -> bool;
    fn file_open(&self) -> bool;
    fn abort(&mut self);
    fn hostname(&self) -> &[u8];
    fn failure(&mut self, error: Error);
}

struct Rx<'a, S: Sockets> {
    io: &'a S,
    socket: S::Handle,
    buf: &'a mut [u8],
    start: usize,
    end: usize,
    wait: Wait,
    pending: usize,
}
impl<'a, S: Sockets> Rx<'a, S> {
    fn new(io: &'a S, socket: S::Handle, buf: &'a mut [u8]) -> Self {
        Self {
            io,
            socket,
            buf,
            start: 0,
            end: 0,
            wait: Wait::Stream,
            pending: 0,
        }
    }
    fn receive(io: &S, socket: S::Handle, wait: Wait, dst: &mut [u8]) -> usize {
        let start = io.now();
        loop {
            let elapsed = io.now().wrapping_sub(start);
            if (wait == Wait::Frame && elapsed > WAIT_MS)
                || (wait == Wait::Stream && elapsed >= WAIT_MS)
            {
                return 0;
            }
            if matches!(wait, Wait::Frame | Wait::Upload) && !io.connected(socket) {
                return 0;
            }
            match io.receive(socket, dst) {
                Ok(n) if n > 0 && n <= dst.len() => return n,
                Ok(0) | Err(Fault::Again) => {}
                _ => return 0,
            }
            if elapsed >= WAIT_MS && wait != Wait::Frame {
                return 0;
            }
            io.delay(if matches!(wait, Wait::Upload | Wait::Raw) {
                2
            } else {
                1
            });
        }
    }
}
impl<S: Sockets> Input for Rx<'_, S> {
    fn available(&self) -> usize {
        self.io.available(self.socket).unwrap_or(0)
    }
    fn begin_body(&mut self, n: usize) {
        self.pending = n
    }
    fn now(&self, _: u32) -> u32 {
        self.io.now()
    }
    fn wait_for(&mut self, w: Wait) {
        self.wait = w
    }
    fn connected(&self) -> bool {
        self.io.connected(self.socket)
    }
    fn batch(&mut self) -> &[u8] {
        if self.start == self.end {
            self.start = 0;
            // Until the head is complete even the next byte can belong
            // to another request. Body reads have an explicit upper bound.
            let n = self.pending.max(1).min(self.buf.len());
            self.end = Self::receive(self.io, self.socket, self.wait, &mut self.buf[..n]);
            self.pending = self.pending.saturating_sub(self.end);
        }
        &self.buf[self.start..self.end]
    }
    fn consume(&mut self, n: usize) {
        self.start += n
    }
    fn read_into(&mut self, dst: &mut [u8]) -> usize {
        if matches!(self.wait, Wait::Frame | Wait::Raw | Wait::Post) {
            return Self::receive(self.io, self.socket, self.wait, dst);
        }
        let b = self.batch();
        let n = b.len().min(dst.len());
        dst[..n].copy_from_slice(&b[..n]);
        self.consume(n);
        n
    }
}

struct Tx<'a, S: Sockets> {
    io: &'a S,
    socket: S::Handle,
    buf: &'a mut Vec<u8>,
    used: usize,
    failed: bool,
}
impl<'a, S: Sockets> Tx<'a, S> {
    fn new(io: &'a S, socket: S::Handle, buf: &'a mut Vec<u8>) -> Self {
        Self {
            io,
            socket,
            buf,
            used: 0,
            failed: false,
        }
    }
    fn send(io: &S, socket: S::Handle, mut bytes: &[u8]) -> Result<()> {
        let mut window = io.now();
        let mut retries = 10;

        while !bytes.is_empty() {
            match io.send(socket, bytes) {
                Ok(0) | Err(Fault::Again) => {
                    io.delay(1);
                    if io.now().wrapping_sub(window) >= 1000 {
                        retries -= 1;
                        if retries == 0 {
                            return Err(Error::Stalled);
                        }
                        window = io.now();
                    }
                }
                Ok(n) if n > 0 && n <= bytes.len() => {
                    bytes = &bytes[n..];
                    window = io.now();
                    retries = 10
                }
                _ => return Err(Error::Stalled),
            }
        }
        Ok(())
    }
}
impl<S: Sockets> Output for Tx<'_, S> {
    fn flush(&mut self) -> Result<()> {
        if self.failed {
            return Err(Error::Stalled);
        }
        let n = core::mem::take(&mut self.used);
        let r = Self::send(self.io, self.socket, &self.buf[..n]);
        self.failed = r.is_err();
        r
    }
    fn write(&mut self, b: &[u8]) -> Result<()> {
        if self.failed {
            return Err(Error::Stalled);
        }
        if b.len() > self.buf.len() - self.used {
            self.flush()?
        }
        if b.len() >= self.buf.len() {
            let r = Self::send(self.io, self.socket, b);
            self.failed = r.is_err();
            return r;
        }
        self.buf[self.used..self.used + b.len()].copy_from_slice(b);
        self.used += b.len();
        Ok(())
    }
}

/// During dispatch the HTTP writer owns the staging block separately from
/// the listeners. A TLS request can release that block and continue sending
/// directly while the other services are suspended.
pub struct Http<'a, S: Sockets> {
    tx: Tx<'a, S>,
    session: &'a mut Session<S>,
}
impl<S: Sockets> Http<'_, S> {
    pub fn connected(&self) -> bool {
        !self.tx.failed && self.tx.io.connected(self.tx.socket)
    }
    pub fn copy_file(&mut self, path: &core::ffi::CStr) -> bool {
        self.flush().is_ok() && self.tx.io.copy_file(self.tx.socket, path)
    }
    pub fn suspend(&mut self, app: &mut impl Service) -> Result<()> {
        self.flush()?;
        *self.tx.buf = Vec::new();
        self.session.suspend(self.tx.io, app);
        Ok(())
    }
    pub fn resume(&mut self) -> Io<()> {
        self.session.resume(self.tx.io)
    }
}
impl<S: Sockets> Output for Http<'_, S> {
    fn flush(&mut self) -> Result<()> {
        self.tx.flush()
    }
    fn write(&mut self, b: &[u8]) -> Result<()> {
        self.tx.write(b)
    }
}

pub struct Session<S: Sockets> {
    http: Option<S::Handle>,
    waiting: Option<(S::Handle, u32)>,
    ws: Option<S::Handle>,
    udp: Option<S::Handle>,
    peer: S::Peer,
    slots: [Client; CLIENTS],
    clients: [Option<S::Handle>; CLIENTS],
    scratch: Vec<u8>,
    restart_udp: bool,
    ap: bool,
}
fn close<S: Sockets>(io: &S, slot: &mut Option<S::Handle>) {
    if let Some(socket) = slot.take() {
        io.close(socket)
    }
}
fn stage(buf: &mut Vec<u8>) -> Result<()> {
    if buf.is_empty() {
        *buf = buffer(BLOCK)?
    }
    Ok(())
}

impl<S: Sockets> Default for Session<S> {
    fn default() -> Self {
        Self {
            http: None,
            waiting: None,
            ws: None,
            udp: None,
            peer: Default::default(),
            slots: Default::default(),
            clients: [None; CLIENTS],
            scratch: Vec::new(),
            restart_udp: false,
            ap: false,
        }
    }
}
impl<S: Sockets> Session<S> {
    pub fn running(&self) -> bool {
        self.http.is_some()
    }
    pub fn start(&mut self, io: &S, ap: bool) -> Io<()> {
        if self.running() {
            return Ok(());
        }
        let http = io.listen(80)?;
        io.phase(Phase::StartWs);
        let ws = match io.listen(81) {
            Ok(socket) => socket,
            Err(e) => {
                io.close(http);
                return Err(e);
            }
        };
        self.http = Some(http);
        self.ap = ap;
        self.ws = Some(ws);
        io.phase(Phase::WsStarted);
        self.udp = io.udp(8134).ok();
        io.phase(Phase::Discovery(self.udp.is_some()));
        Ok(())
    }
    fn close_ws(&mut self, io: &S, app: &mut impl Service) {
        for i in 0..CLIENTS {
            if let Some(socket) = self.clients[i].take() {
                app.select_client(i);
                let mut tx = Tx::new(io, socket, &mut self.scratch);
                let _ = self.slots[i].disconnect(&mut tx, app, Some(1000));
                io.close(socket);
            }
        }
        close(io, &mut self.ws);
    }
    pub fn stop(&mut self, io: &S, app: &mut impl Service) {
        let Some(listener) = self.http.take() else {
            return;
        };
        if app.active() && app.file_open() {
            app.abort()
        }
        if self.ws.is_some() {
            io.phase(Phase::WsStopping);
            self.close_ws(io, app);
            io.phase(Phase::WsStopped);
        }
        close(io, &mut self.udp);
        self.restart_udp = false;
        io.delay(20);
        io.close(listener);
        io.phase(Phase::HttpStopped);
        io.delay(10);
        if let Some((socket, _)) = self.waiting.take() {
            io.close(socket)
        }
        self.scratch = Vec::new();
    }
    pub fn suspend(&mut self, io: &S, app: &mut impl Service) {
        if !app.active() {
            self.close_ws(io, app)
        }
        self.restart_udp |= self.udp.is_some();
        close(io, &mut self.udp);
        self.scratch = Vec::new();
        io.phase(Phase::Suspended);
    }
    pub fn resume(&mut self, io: &S) -> Io<()> {
        if !self.running() {
            return Ok(());
        }
        let ws = if self.ws.is_none() {
            io.listen(81).map(|socket| self.ws = Some(socket))
        } else {
            Ok(())
        };
        if ws.is_err() {
            io.phase(Phase::RestartFailed);
        }
        if core::mem::take(&mut self.restart_udp) {
            self.udp = io.udp(8134).ok()
        }
        io.phase(Phase::Resumed);
        ws
    }
    #[inline(never)]
    pub fn pump(&mut self, io: &S, app: &mut impl Service) {
        let Some(listener) = self.http else { return };
        self.http_pump(io, listener, app);
        if let Some(ws) = self.ws {
            self.ws_pump(io, ws, app)
        }
        if let Some(socket) = self.udp {
            self.discovery(io, socket, app.hostname())
        }
    }
    #[inline(never)]
    fn http_pump(&mut self, io: &S, listener: S::Handle, app: &mut impl Service) {
        let (socket, tick) = match self.waiting.take() {
            Some(pair) => pair,
            None => match io.accept(listener, true) {
                Ok(socket) => (socket, io.now()),
                Err(_) => {
                    io.delay(1);
                    return;
                }
            },
        };
        if !io.connected(socket) {
            io.close(socket);
            return;
        }
        let Ok(ready) = io.readable(socket) else {
            io.close(socket);
            return;
        };
        if !ready {
            if io.now().wrapping_sub(tick) <= WAIT_MS {
                self.waiting = Some((socket, tick))
            } else {
                io.close(socket)
            }
            io.yield_task();
            return;
        }
        let result = self.request(io, socket, app);
        if result == Err(Error::Stalled) {
            let _ = io.shutdown(socket);
        }
        io.close(socket);
        if let Err(e @ (Error::Limit | Error::Stalled)) = result {
            app.failure(e)
        }
    }
    #[inline(never)]
    fn request(&mut self, io: &S, socket: S::Handle, app: &mut impl Service) -> Result<()> {
        stage(&mut self.scratch)?;
        let req = head::parse(&mut Rx::new(io, socket, &mut self.scratch), app);
        let mut scratch = core::mem::take(&mut self.scratch);
        let mut out = Http {
            tx: Tx::new(io, socket, &mut scratch),
            session: self,
        };
        let result = match req {
            Ok(req) => app.dispatch(req, out.session.ap, &mut out),
            Err(Error::BadUpload) if io.connected(socket) => out.write(response::BAD_UPLOAD),
            Err(Error::LengthRequired) if io.connected(socket) => {
                out.write(response::LENGTH_REQUIRED)
            }
            Err(e) => Err(e),
        }
        .and_then(|_| out.flush());
        self.scratch = scratch;
        result
    }
    fn release_lost(&mut self, io: &S, app: &mut impl Service) {
        for i in 0..CLIENTS {
            if let Some(socket) = self.clients[i].filter(|&socket| !io.connected(socket)) {
                app.select_client(i);
                let _ =
                    self.slots[i].disconnect(&mut Tx::new(io, socket, &mut Vec::new()), app, None);
                close(io, &mut self.clients[i]);
            }
        }
    }
    #[inline(never)]
    fn ws_pump(&mut self, io: &S, listener: S::Handle, app: &mut impl Service) {
        // Drain at most one backlog. Peers can refill it while we accept.
        for _ in 0..4 {
            let Ok(socket) = io.accept(listener, false) else {
                break;
            };
            self.release_lost(io, app);
            if let Some(id) = websocket::admit(&mut self.slots, io.now()) {
                self.clients[id] = Some(socket);
                if io.no_delay(socket).is_err() {
                    self.slots[id] = Client::default();
                    close(io, &mut self.clients[id]);
                }
            } else {
                io.close(socket)
            }
        }
        for (id, slot) in self.slots.iter_mut().enumerate() {
            let Some(socket) = self.clients[id] else {
                continue;
            };
            let ready = io.readable(socket).unwrap_or(false);
            app.select_client(id);
            // A header read must not take the next line or frame off TCP.
            let mut byte = [0];
            let mut rx = Rx::new(io, socket, &mut byte);
            let result = if ready && stage(&mut self.scratch).is_err() {
                Err(Error::Limit)
            } else {
                let mut tx = Tx::new(io, socket, &mut self.scratch);
                slot.service(io.now(), ready, &mut rx, &mut tx, app)
                    .and_then(|_| tx.flush())
            };
            if let Err(e) = result {
                if slot.active() {
                    let _ = slot.disconnect(&mut Tx::new(io, socket, &mut Vec::new()), app, None);
                }
                app.failure(e)
            }
            if !slot.active() {
                close(io, &mut self.clients[id])
            }
        }
        let now = io.now();
        for (id, slot) in self.slots.iter_mut().enumerate() {
            if let Some(socket) = self.clients[id] {
                app.select_client(id);
                let mut tx = Tx::new(io, socket, &mut self.scratch);
                if slot.first_sight() && !io.connected(socket) {
                    let _ = slot.disconnect(&mut tx, app, None);
                } else {
                    let _ = slot.expire(now, &mut tx, app);
                }
                if !slot.active() {
                    close(io, &mut self.clients[id])
                }
            }
        }
    }
    #[inline(never)]
    fn discovery(&mut self, io: &S, socket: S::Handle, host: &[u8]) {
        let mut packet = [0; 15];
        let Ok(n) = io.receive_from(socket, &mut packet, &mut self.peer) else {
            return;
        };
        if n > packet.len() || packet[..n].split(|&b| b == 0).next() != Some(b"hello") {
            return;
        }
        let host = if host.is_empty() { b"crosspoint" } else { host };
        let mut reply = [0; 95];
        let mut used = 0;
        for bytes in [b"crosspoint (on ".as_slice(), host, b");81"] {
            let n = bytes.len().min(reply.len() - used);
            reply[used..used + n].copy_from_slice(&bytes[..n]);
            used += n;
        }
        let _ = io.send_to(socket, &reply[..used], &self.peer);
    }
}
