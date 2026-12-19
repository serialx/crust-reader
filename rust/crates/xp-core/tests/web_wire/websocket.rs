use super::*;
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
    last: u32,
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
            self.url = copy(split(get, b' ').map_or(get, |(url, _)| url))?;
        } else if let Some((k, v)) = split(line, b':') {
            let v = v.strip_prefix(b" ").unwrap_or(v);
            if k.eq_ignore_ascii_case(b"Connection") {
                self.connection |= v.windows(7).any(|s| s.eq_ignore_ascii_case(b"upgrade"))
            } else if k.eq_ignore_ascii_case(b"Upgrade") {
                self.upgrade |= v.eq_ignore_ascii_case(b"websocket")
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Version") {
                self.version = number(v) as u16
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Key") {
                self.key = copy(v.trim_ascii())?
            } else if k.eq_ignore_ascii_case(b"Sec-WebSocket-Protocol") {
                self.protocol = !v.is_empty()
            }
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
        frame(out, 9, &[])?;
        events.event(Event::Connect, &self.url, out)?;
        Ok(true)
    }
}

fn frame(out: &mut impl Output, opcode: u8, data: &[u8]) -> Result<()> {
    let n = data.len();
    if n > MAX_FRAME {
        return Err(Error::Limit);
    }
    if n < 126 {
        out.write(&[0x80 | opcode, n as u8])?
    } else {
        out.write(&[0x80 | opcode, 126, (n >> 8) as u8, n as u8])?
    }
    out.write(data)
}
pub fn text(out: &mut impl Output, data: &[u8]) -> Result<()> {
    frame(out, 1, data)
}

fn incoming(
    input: &mut impl Input,
    out: &mut impl Output,
    events: &mut impl Events,
) -> Result<Option<u16>> {
    let mut head = [0; 2];
    if read(input, &mut head) != 2 {
        return Ok(Some(1002));
    }
    let length = head[1] & 127;
    let n = if length < 126 {
        length as u64
    } else {
        let count = if length == 126 { 2 } else { 8 };
        let mut bytes = [0; 8];
        if read(input, &mut bytes[8 - count..]) != count {
            return Ok(Some(1002));
        }
        u64::from_be_bytes(bytes)
    };
    if n > MAX_FRAME as u64 {
        return Ok(Some(1009));
    }
    let mut key = [0; 4];
    if head[1] & 128 != 0 && read(input, &mut key) != 4 {
        return Ok(Some(1002));
    }
    let Ok(mut data) = buffer(n as usize) else {
        return Ok(Some(1011));
    };
    if read(input, &mut data) != data.len() {
        return Ok(Some(1002));
    }
    for (i, b) in data.iter_mut().enumerate() {
        *b ^= key[i % 4]
    }
    let fin = head[0] & 128 != 0;
    let event = match head[0] & 15 {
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
            frame(out, 10, &data)?;
            Event::Ping
        }
        10 => Event::Pong,
        _ => return Ok(Some(1002)),
    };
    events.event(event, &data, out)?;
    Ok(None)
}
pub fn admit(slots: &mut [Client; CLIENTS], now: u32) -> Option<usize> {
    let index = slots.iter().position(|c| !c.active())?;
    slots[index] = Client {
        state: State::Header(Handshake::default()),
        last: now,
    };
    Some(index)
}
impl Client {
    pub fn active(&self) -> bool {
        !matches!(self.state, State::Free)
    }
    fn disconnect(
        &mut self,
        out: &mut impl Output,
        events: &mut impl Events,
        code: Option<u16>,
    ) -> Result<()> {
        let open = matches!(self.state, State::Open);
        self.state = State::Free;
        let sent = if let Some(code) = code.filter(|_| open) {
            frame(out, 8, &code.to_be_bytes())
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
                    let mut line = Vec::new();
                    let mut reader = Reader {
                        input,
                        remaining: None,
                    };
                    while let Some(c) = reader.byte() {
                        if c == b'\n' {
                            break;
                        }
                        append(&mut line, &[c], LINE)?;
                    }
                    let line = line.trim_ascii();
                    if line.is_empty() {
                        if !handshake.reply(out, events)? {
                            return self.disconnect(out, events, None);
                        }
                        self.state = State::Open;
                        self.last = now;
                    } else {
                        handshake.header(line)?
                    }
                }
                State::Open => {
                    if let Some(code) = incoming(input, out, events)? {
                        return self.disconnect(out, events, Some(code));
                    }
                    self.last = now;
                }
            }
        }
        if now.wrapping_sub(self.last) > IDLE_MS {
            self.disconnect(out, events, Some(1000))?
        }
        Ok(())
    }
}
