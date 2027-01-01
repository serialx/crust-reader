//! The wire side of the application's synchronous HTTP transport. Redirect
//! and file policy belong to the existing transfer owner. No I/O here
//! depends on a particular scheduler or board.
extern crate alloc;
use alloc::vec::Vec;
use core::{fmt::Write, str};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Memory,
    Timeout,
    Closed,
    Network,
    Invalid,
    Aborted,
    Truncated,
    Storage,
}
pub type Result<T> = core::result::Result<T, Error>;

pub trait Stream {
    fn read(&mut self, out: &mut [u8]) -> Result<usize>;
    fn write(&mut self, bytes: &[u8]) -> Result<usize>;
    fn write_all(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let n = self.write(bytes)?;
            if n == 0 || n > bytes.len() {
                return Err(Error::Closed);
            }
            bytes = &bytes[n..];
        }
        Ok(())
    }
}
pub trait Connect {
    type Connection: Stream;
    fn connect(&mut self, origin: Url<'_>, timeout: u32) -> Result<Self::Connection>;
    fn millis(&self) -> u32;
}

#[derive(Clone, Copy)]
pub struct Url<'a> {
    pub tls: bool,
    pub host: &'a str,
    pub port: u16,
    pub path: &'a str,
}
impl<'a> Url<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self> {
        let text = str::from_utf8(raw).map_err(|_| Error::Invalid)?;
        if text.contains(['\r', '\n', '\0']) {
            return Err(Error::Invalid);
        }
        let (scheme, rest) = text.split_once("://").ok_or(Error::Invalid)?;
        let tls = scheme.eq_ignore_ascii_case("https");
        if !tls && !scheme.eq_ignore_ascii_case("http") {
            return Err(Error::Invalid);
        }
        let rest = rest.split('#').next().unwrap_or_default();
        let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let authority = authority.rsplit('@').next().unwrap_or_default();
        let (host, port) = if let Some((h, digits)) = authority.rsplit_once(':') {
            if digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::Invalid);
            }
            (h, digits.parse().map_err(|_| Error::Invalid)?)
        } else {
            (authority, if tls { 443 } else { 80 })
        };
        if host.is_empty() || port == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            tls,
            host,
            port,
            path,
        })
    }
}

#[derive(Default)]
pub struct Buffer(Vec<u8>);
impl Buffer {
    pub fn append(&mut self, b: &[u8]) -> Result<()> {
        self.0.try_reserve(b.len()).map_err(|_| Error::Memory)?;
        self.0.extend_from_slice(b);
        Ok(())
    }
    pub fn set(&mut self, b: &[u8]) -> Result<()> {
        self.0.clear();
        self.append(b)
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn field(&mut self, name: &[u8], value: &[u8]) -> Result<()> {
        if name
            .iter()
            .chain(value)
            .any(|b| matches!(b, b'\r' | b'\n' | 0))
        {
            return Err(Error::Invalid);
        }
        self.append(name)?;
        self.append(b": ")?;
        self.append(value)?;
        self.append(b"\r\n")
    }
}
impl Write for Buffer {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.append(s.as_bytes()).map_err(|_| core::fmt::Error)
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Facts {
    pub status: i32,
    pub length: usize,
    pub known_length: bool,
    pub complete: bool,
    pub aborted: bool,
}
#[derive(Default)]
pub struct Response {
    pub facts: Facts,
    headers: Buffer,
}
impl Response {
    pub fn fields(&self) -> impl Iterator<Item = (&[u8], &[u8])> {
        self.headers
            .bytes()
            .split(|&b| b == b'\n')
            .filter_map(|line| {
                let i = line.iter().position(|&b| b == b':')?;
                let value = &line[i + 1..];
                Some((
                    &line[..i],
                    &value[value.iter().position(|&b| b != b' ').unwrap_or(value.len())..],
                ))
            })
    }
    pub fn field(&self, name: &[u8]) -> Option<&[u8]> {
        self.fields()
            .find_map(|(k, v)| k.eq_ignore_ascii_case(name).then_some(v))
    }
    pub fn combined(&self, name: &[u8]) -> Result<Buffer> {
        let mut output = Buffer::default();
        for (_, v) in self.fields().filter(|(k, _)| k.eq_ignore_ascii_case(name)) {
            if !output.0.is_empty() {
                output.append(b", ")?;
            }
            output.append(v)?;
        }
        Ok(output)
    }
}
pub trait Sink {
    fn aborted(&mut self) -> bool {
        false
    }
    fn chunk(&mut self, data: &[u8], response: &Response) -> Result<()>;
}

pub struct Request {
    pub url: Buffer,
    pub agent: Buffer,
    pub headers: Buffer,
    pub timeout: u32,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            url: Buffer::default(),
            agent: Buffer::default(),
            headers: Buffer::default(),
            timeout: 15000,
        }
    }
}
impl Request {
    pub fn begin(&mut self, url: &[u8]) -> Result<()> {
        Url::parse(url)?;
        self.headers.0.clear();
        self.url.set(url)
    }
    fn head(&self, method: &str, body: usize) -> Result<Buffer> {
        if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') {
            return Err(Error::Invalid);
        }
        let url = Url::parse(self.url.bytes())?;
        let mut wire = Buffer::default();
        wire.append(method.as_bytes())?;
        wire.append(if url.path.starts_with('/') {
            b" "
        } else {
            b" /"
        })?;
        wire.append(url.path.as_bytes())?;
        wire.append(b" HTTP/1.1\r\nHost: ")?;
        wire.append(url.host.as_bytes())?;
        if url.port != if url.tls { 443 } else { 80 } {
            write!(wire, ":{}", url.port).map_err(|_| Error::Memory)?;
        }
        wire.append(b"\r\n")?;
        wire.field(
            b"User-Agent",
            if self.agent.0.is_empty() {
                b"FreeInk-ESP32"
            } else {
                self.agent.bytes()
            },
        )?;
        wire.field(b"Connection", b"keep-alive")?;
        wire.append(self.headers.bytes())?;
        if body > 0 {
            write!(wire, "Content-Length: {body}\r\n").map_err(|_| Error::Memory)?;
        }
        wire.append(b"\r\n")?;
        Ok(wire)
    }
    pub fn send(
        &self,
        io: &mut impl Connect,
        method: &str,
        body: &[u8],
        sink: &mut impl Sink,
        response: &mut Response,
    ) -> Result<()> {
        *response = Response::default();
        let result = self.attempt(io, method, body, sink, response);
        response.facts.aborted = result == Err(Error::Aborted);
        response.facts.complete = result.is_ok();
        result
    }
    fn attempt(
        &self,
        io: &mut impl Connect,
        method: &str,
        body: &[u8],
        sink: &mut impl Sink,
        response: &mut Response,
    ) -> Result<()> {
        if sink.aborted() {
            return Err(Error::Aborted);
        }
        let input = self.transmit(io, method, body)?;
        self.receive(io, input, method, sink, response)
    }

    fn transmit<C: Connect>(
        &self,
        io: &mut C,
        method: &str,
        body: &[u8],
    ) -> Result<Input<C::Connection>> {
        let mut input = Input::new(io.connect(Url::parse(self.url.bytes())?, self.timeout)?)?;
        input
            .stream
            .write_all(self.head(method, body.len())?.bytes())?;
        input.stream.write_all(body)?;
        Ok(input)
    }

    /// Clipping and extension sync reuse the request buffer for the answer.
    /// Complete the upload before lending any of those bytes to the sink.
    pub fn in_place(
        &self,
        io: &mut impl Connect,
        method: &str,
        buffer: &mut [u8],
        used: usize,
        reply: &mut Response,
    ) -> Result<usize> {
        *reply = Response::default();
        let body = buffer.get(..used).ok_or(Error::Invalid)?;
        let input = self.transmit(io, method, body)?;
        let mut target = Window { buffer, written: 0 };
        let result = self.receive(io, input, method, &mut target, reply);
        reply.facts.complete = result.is_ok();
        result.map(|()| target.written)
    }

    fn receive<C: Connect>(
        &self,
        io: &C,
        mut input: Input<C::Connection>,
        method: &str,
        sink: &mut impl Sink,
        response: &mut Response,
    ) -> Result<()> {
        let start = io.millis();
        let mut total = 0;
        let mut line = Buffer::default();
        for n in 0..=65 {
            input.line(&mut line, &mut total, sink, || {
                io.millis().wrapping_sub(start) >= self.timeout
            })?;
            let value = line.bytes();
            if n == 0 {
                response.facts.status = number(value.get(9..12).ok_or(Error::Invalid)?, 10)? as i32;
            } else if value.is_empty() {
                break;
            } else if n > 64 {
                return Err(Error::Invalid);
            } else if let Some(i) = value.iter().position(|&b| b == b':') {
                if value.len() > 4096 {
                    if value[..i].eq_ignore_ascii_case(b"content-security-policy") {
                        continue;
                    }
                    return Err(Error::Invalid);
                }
                line.0[..i].make_ascii_lowercase();
                response.headers.append(line.bytes())?;
                response.headers.append(b"\n")?;
            }
        }
        if let Some(value) = response.field(b"content-length") {
            let length = number(value, 10)?;
            response.facts.length = length;
            response.facts.known_length = true;
        }
        if method == "HEAD" || matches!(response.facts.status, 204 | 304) {
            return Ok(());
        }
        let transfer = response.field(b"transfer-encoding").unwrap_or_default();
        if transfer
            .windows(7)
            .any(|w| w.eq_ignore_ascii_case(b"chunked"))
        {
            loop {
                input.line(&mut line, &mut 0, sink, || false)?;
                let n = number(
                    line.bytes()
                        .split(|&b| b == b';')
                        .next()
                        .unwrap_or_default(),
                    16,
                )?;
                if n == 0 {
                    let mut trailer = 0;
                    loop {
                        input.line(&mut line, &mut trailer, sink, || false)?;
                        if line.bytes().is_empty() {
                            return Ok(());
                        }
                    }
                }
                input.take(Some(n), sink, response)?;
                input.line(&mut line, &mut 0, sink, || false)?;
                if !line.bytes().is_empty() {
                    return Err(Error::Invalid);
                }
            }
        }
        if !transfer.is_empty() && !transfer.eq_ignore_ascii_case(b"identity") {
            return Err(Error::Invalid);
        }
        input.take(
            response.facts.known_length.then_some(response.facts.length),
            sink,
            response,
        )
    }
}
fn number(bytes: &[u8], radix: u32) -> Result<usize> {
    usize::from_str_radix(
        str::from_utf8(bytes).map_err(|_| Error::Invalid)?.trim(),
        radix,
    )
    .map_err(|_| Error::Invalid)
}

struct Input<S> {
    stream: S,
    buf: Vec<u8>,
    pos: usize,
    end: usize,
}
impl<S: Stream> Input<S> {
    fn new(stream: S) -> Result<Self> {
        let mut buf = Vec::new();
        buf.try_reserve_exact(2048).map_err(|_| Error::Memory)?;
        buf.resize(2048, 0);
        Ok(Self {
            stream,
            buf,
            pos: 0,
            end: 0,
        })
    }
    fn fill(&mut self, sink: &mut impl Sink) -> Result<bool> {
        if sink.aborted() {
            return Err(Error::Aborted);
        }
        if self.pos == self.end {
            self.pos = 0;
            self.end = self.stream.read(&mut self.buf)?;
        }
        Ok(self.end > 0)
    }
    fn line(
        &mut self,
        out: &mut Buffer,
        total: &mut usize,
        sink: &mut impl Sink,
        expired: impl Fn() -> bool,
    ) -> Result<()> {
        out.0.clear();
        loop {
            if expired() {
                return Err(Error::Timeout);
            }
            if !self.fill(sink)? {
                return Err(Error::Truncated);
            }
            let available = &self.buf[self.pos..self.end];
            let n = available
                .iter()
                .position(|&b| b == b'\n')
                .unwrap_or(available.len());
            *total += n + usize::from(n < available.len());
            if *total > 8192 {
                return Err(Error::Invalid);
            }
            out.append(&available[..n])?;
            self.pos += n;
            if n < available.len() {
                self.pos += 1;
                if out.0.last() == Some(&b'\r') {
                    out.0.pop();
                }
                return Ok(());
            }
        }
    }
    fn take(
        &mut self,
        mut count: Option<usize>,
        sink: &mut impl Sink,
        response: &Response,
    ) -> Result<()> {
        while count != Some(0) {
            if !self.fill(sink)? {
                return if count.is_none() {
                    Ok(())
                } else {
                    Err(Error::Truncated)
                };
            }
            let n = (self.end - self.pos).min(count.unwrap_or(usize::MAX));
            sink.chunk(&self.buf[self.pos..self.pos + n], response)?;
            self.pos += n;
            if let Some(left) = count.as_mut() {
                *left -= n;
            }
        }
        Ok(())
    }
}

struct Window<'a> {
    buffer: &'a mut [u8],
    written: usize,
}
impl Sink for Window<'_> {
    fn chunk(&mut self, chunk: &[u8], _: &Response) -> Result<()> {
        if chunk.len() >= self.buffer.len() - self.written {
            return Err(Error::Storage);
        }
        self.buffer[self.written..][..chunk.len()].copy_from_slice(chunk);
        self.written += chunk.len();
        Ok(())
    }
}
impl Sink for Buffer {
    fn chunk(&mut self, chunk: &[u8], _: &Response) -> Result<()> {
        self.append(chunk)
    }
}
