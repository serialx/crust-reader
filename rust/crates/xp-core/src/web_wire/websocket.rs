#![forbid(unsafe_code)]
use super::*;
use embedded_websocket::{WebSocketSendMessageType as Message, WebSocketServer, WebSocketState};
pub const CLIENTS: usize = 2;
pub const IDLE_MS: u32 = 120000;
const MAX_FRAME: usize = 15 * 1024;
const BAD:&[u8]=b"HTTP/1.1 400 Bad Request\r\nServer: arduino-WebSocket-Server\r\nContent-Type: text/plain\r\nContent-Length: 32\r\nConnection: close\r\nSec-WebSocket-Version: 13\r\n\r\nThis is a Websocket server only!";
const GUID: &[u8] = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Default)]
struct Handshake {
    url: Vec<u8>,
    key: Vec<u8>,
    connection: bool,
    upgrade: bool,
    protocol: bool,
    version: u16,
}
#[derive(Default)]
enum State {
    #[default]
    Free,
    Header(Handshake),
    Open,
}
#[derive(Default)]
pub struct Client {
    state: State,
    last: Option<u32>,
    fragmented: bool,
}

pub trait Events {
    /// The SDK SHA-1 primitive over the concatenated slices.
    fn digest(&self, key: &[u8], guid: &[u8]) -> [u8; 20];
    fn event(&mut self, event: Event, bytes: &[u8], out: &mut impl Output) -> Result<()>;
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Event {
    Disconnect,
    Connect,
    Text,
    Binary,
    TextStart,
    BinaryStart,
    Fragment,
    Final,
    Ping,
    Pong,
}

fn accept(hash: [u8; 20]) -> [u8; 28] {
    let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = [b'='; 28];
    for (chunk, dst) in hash.chunks(3).zip(encoded.chunks_mut(4)) {
        let (a, b, c) = (chunk[0], chunk[1], chunk.get(2).copied().unwrap_or(0));
        dst[0] = chars[(a >> 2) as usize];
        dst[1] = chars[((a & 3) << 4 | b >> 4) as usize];
        dst[2] = chars[((b & 15) << 2 | c >> 6) as usize];
        if chunk.len() == 3 {
            dst[3] = chars[(c & 63) as usize]
        }
    }
    encoded
}
impl Handshake {
    fn header(&mut self, line: &[u8]) -> Result<()> {
        if let Some(get) = line.strip_prefix(b"GET ") {
            if !self.url.is_empty() || get.iter().filter(|&&c| c == b' ').count() != 1 {
                return Err(Error::Invalid);
            }
            self.url = copy(split(get, b' ').map_or(get, |(url, _)| url))?;
        } else if let Some((k, v)) = split(line, b':') {
            let v = v.trim_ascii();
            if k.is_empty() || k.iter().any(|c| c.is_ascii_whitespace()) {
                return Err(Error::Invalid);
            }
            if k.eq_ignore_ascii_case(b"Connection") {
                self.connection |= v
                    .split(|&c| c == b',')
                    .any(|s| s.trim_ascii().eq_ignore_ascii_case(b"upgrade"))
            } else if k.eq_ignore_ascii_case(b"Upgrade") {
                self.upgrade |= v.eq_ignore_ascii_case(b"websocket")
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Version") {
                if v != b"13" || self.version != 0 {
                    return Err(Error::Invalid);
                }
                self.version = 13
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Key") {
                if !self.key.is_empty() {
                    return Err(Error::Invalid);
                }
                self.key = copy(v)?
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Protocol") {
                self.protocol = v
                    .split(|&c| c == b',')
                    .any(|s| s.trim_ascii() == b"arduino");
            }
        } else {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn reply(&self, out: &mut impl Output, events: &mut impl Events) -> Result<bool> {
        if !(self.connection
            && self.upgrade
            && self.version == 13
            && !self.url.is_empty()
            && !self.key.is_empty())
        {
            out.write(BAD)?;
            return Ok(false);
        }
        out.write(b"HTTP/1.1 101 Switching Protocols\r\nServer: arduino-WebSocketsServer\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Accept: ")?;
        out.write(&accept(events.digest(&self.key, GUID)))?;
        out.write(b"\r\n")?;
        if self.protocol {
            out.write(b"Sec-WebSocket-Protocol: arduino\r\n")?
        }
        out.write(b"\r\n")?;
        out.flush()?;
        frame(out, Message::Ping, &[])?;
        events.event(Event::Connect, &self.url, out)?;
        Ok(true)
    }
}

fn codec() -> WebSocketServer {
    let mut server = WebSocketServer::new_server();
    server.state = WebSocketState::Open;
    server
}

fn frame(out: &mut impl Output, kind: Message, data: &[u8]) -> Result<()> {
    if data.len() > MAX_FRAME {
        return Err(Error::Limit);
    }
    // Control frames and ordinary progress messages fit without an allocation.
    let mut small = [0; 129];
    let mut large;
    let dst = if data.len() <= 125 {
        &mut small[..]
    } else {
        large = buffer(data.len() + 4)?;
        &mut large
    };
    let n = codec()
        .write(kind, true, data, dst)
        .map_err(|_| Error::Invalid)?;
    out.write(&dst[..n])?;
    out.flush()
}
pub fn text(out: &mut impl Output, data: &[u8]) -> Result<()> {
    frame(out, Message::Text, data)
}

#[inline(never)]
fn incoming(
    fragmented: &mut bool,
    input: &mut impl Input,
    out: &mut impl Output,
    events: &mut impl Events,
) -> Result<Option<u16>> {
    input.wait_for(Wait::Frame);
    let mut head = [0; 14];
    if read(input, &mut head[..2]) != 2 {
        return Ok(Some(1002));
    }
    let op = head[0] & 15;
    if head[1] & 128 == 0
        || head[0] & 0x70 != 0
        || (op >= 8 && (head[0] & 128 == 0 || head[1] & 127 > 125))
    {
        return Ok(Some(1002));
    }
    if !input.connected() {
        return Ok(None);
    }
    let length = head[1] & 127;
    let mut offset = 2;
    let n = if length < 126 {
        length as u64
    } else {
        let count = if length == 126 { 2 } else { 8 };
        let mut bytes = [0; 8];
        if read(input, &mut bytes[8 - count..]) != count {
            return Ok(Some(1002));
        }
        head[offset..offset + count].copy_from_slice(&bytes[8 - count..]);
        offset += count;
        u64::from_be_bytes(bytes)
    };
    if (length == 126 && n < 126) || (length == 127 && n <= 65535) || (op == 8 && n == 1) {
        return Ok(Some(1002));
    }
    if n > MAX_FRAME as u64 {
        return Ok(Some(1009));
    }
    if read(input, &mut head[offset..offset + 4]) != 4 {
        return Ok(Some(1002));
    }
    if !input.connected() {
        return Ok(None);
    }
    let Ok(mut data) = buffer(n as usize) else {
        return Ok(Some(1011));
    };
    // We deliver individual fragments, including control frames between
    // fragments. Keep the sequence here and use a fresh codec per frame.
    let fin = head[0] & 128 != 0;
    if op <= 2 {
        if (op == 0) != *fragmented {
            return Ok(Some(1002));
        }
        *fragmented = !fin;
        if op == 0 {
            head[0] |= 2;
        }
    }
    let mut decoder = codec();
    if decoder.read(&head[..offset + 4], &mut []).is_err() {
        return Ok(Some(1002));
    }
    let mut masked = [0; 128];
    for chunk in data.chunks_mut(masked.len()) {
        let src = &mut masked[..chunk.len()];
        if read(input, src) != src.len()
            || !decoder
                .read(src, chunk)
                .is_ok_and(|r| r.len_to == chunk.len())
        {
            return Ok(Some(1002));
        }
    }
    if op == 1 && fin && core::str::from_utf8(&data).is_err() {
        return Ok(Some(1007));
    }
    let event = match op {
        0 => {
            if fin {
                Event::Final
            } else {
                Event::Fragment
            }
        }
        1 => {
            if fin {
                Event::Text
            } else {
                Event::TextStart
            }
        }
        2 => {
            if fin {
                Event::Binary
            } else {
                Event::BinaryStart
            }
        }
        8 => return Ok(Some(1000)),
        9 => {
            frame(out, Message::Pong, &data)?;
            Event::Ping
        }
        10 => Event::Pong,
        _ => return Ok(Some(1002)),
    };
    events.event(event, &data, out)?;
    Ok(None)
}
pub fn admit(slots: &mut [Client; CLIENTS], _now: u32) -> Option<usize> {
    let index = slots.iter().position(|c| !c.active())?;
    slots[index] = Client {
        state: State::Header(Handshake::default()),
        last: None,
        fragmented: false,
    };
    Some(index)
}
impl Client {
    pub(super) fn first_sight(&self) -> bool {
        self.last.is_none()
    }
    pub fn active(&self) -> bool {
        !matches!(self.state, State::Free)
    }
    pub(super) fn disconnect(
        &mut self,
        out: &mut impl Output,
        events: &mut impl Events,
        code: Option<u16>,
    ) -> Result<()> {
        let open = matches!(self.state, State::Open);
        self.state = State::Free;
        let sent = if let Some(code) = code.filter(|_| open) {
            frame(out, Message::CloseReply, &code.to_be_bytes())
        } else {
            Ok(())
        };
        events.event(Event::Disconnect, &[], out)?;
        sent
    }
    /// One header line or one complete frame per loop, then the reader idle check.
    pub fn pump(
        &mut self,
        now: u32,
        ready: bool,
        input: &mut impl Input,
        out: &mut impl Output,
        events: &mut impl Events,
    ) -> Result<()> {
        self.service(now, ready, input, out, events)?;
        self.expire(now, out, events)
    }
    pub(super) fn expire(
        &mut self,
        now: u32,
        out: &mut impl Output,
        events: &mut impl Events,
    ) -> Result<()> {
        if self.active() && now.wrapping_sub(*self.last.get_or_insert(now)) > IDLE_MS {
            self.disconnect(out, events, Some(1000))?
        }
        Ok(())
    }
    pub(super) fn service(
        &mut self,
        now: u32,
        ready: bool,
        input: &mut impl Input,
        out: &mut impl Output,
        events: &mut impl Events,
    ) -> Result<()> {
        let result = self.step(now, ready, input, out, events);
        // Release the slot after the callback loan ends, even on a short send.
        if result.is_err() && self.active() {
            self.disconnect(out, events, None)?
        }
        result
    }
    fn step(
        &mut self,
        now: u32,
        ready: bool,
        input: &mut impl Input,
        out: &mut impl Output,
        events: &mut impl Events,
    ) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        if !input.connected() {
            return self.disconnect(out, events, None);
        }
        if ready {
            match &mut self.state {
                State::Free => return Ok(()),
                State::Header(handshake) => {
                    input.wait_for(Wait::Stream);
                    let mut line = Vec::new();
                    let mut reader = Reader {
                        input,
                        remaining: None,
                    };
                    reader.line(&mut line, false)?;
                    let line = line.trim_ascii();
                    if handshake.url.is_empty()
                        && !(line.starts_with(b"GET /") && line.ends_with(b" HTTP/1.1"))
                    {
                        return Err(Error::Invalid);
                    }
                    if line.is_empty()
                        && (handshake.key.len() != 24
                            || !handshake.key.ends_with(b"==")
                            || !handshake.key[..22]
                                .iter()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/')))
                    {
                        return Err(Error::Invalid);
                    }
                    if line.is_empty() {
                        if !handshake.reply(out, events)? {
                            out.flush()?;
                            return self.disconnect(out, events, None);
                        }
                        self.state = State::Open;
                        self.last = Some(input.now(now));
                    } else {
                        handshake.header(line)?
                    }
                }
                State::Open => {
                    if let Some(code) = incoming(&mut self.fragmented, input, out, events)? {
                        return self.disconnect(out, events, Some(code));
                    }
                    self.last = Some(input.now(now));
                }
            }
        }
        Ok(())
    }
}
