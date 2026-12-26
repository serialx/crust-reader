#![forbid(unsafe_code)]
//! Push adapter for JsonSax. The SDK reports container edges even for
//! mismatched closers and accepts loose punctuation, so reader::document
//! (a strict pull reader) cannot supply the same events.
use super::{Error, Vec};
use crate::json::reader::{self, Kind, SliceLexer, StringPolicy};

const TOKEN: usize = 2047;
pub(crate) const DEPTH: usize = 32;

pub(crate) trait Events {
    fn open(&mut self, object: bool);
    fn close(&mut self, object: bool) -> Result<(), Error>;
    fn token(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), Error>;
}

#[derive(Default, Clone, Copy)]
enum Scan {
    #[default]
    Idle,
    Number,
    Literal(&'static [u8], Kind),
    String(Kind),
    Escape(Kind),
    Unicode(Kind, usize),
}

#[derive(Default)]
pub(crate) struct Sax {
    scan: Scan,
    value: bool,
    arrays: u32,
    depth: usize,
    token: Vec<u8>,
    overflow: bool,
    escape: [u8; 6],
    high: Option<u32>,
    error: Option<Error>,
}

impl Sax {
    pub fn write(&mut self, input: &[u8], sink: &mut impl Events) -> Result<(), Error> {
        if let Some(error) = self.error {
            return Err(error);
        }
        for &b in input {
            if let Err(error) = self.step(b, sink) {
                self.error = Some(error);
                return Err(error);
            }
        }
        Ok(())
    }

    // JsonSax does not flush an unfinished scalar at EOF.
    pub fn finish(&self) -> Result<(), Error> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.depth != 0 {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.overflow |= self.token.len() + bytes.len() > TOKEN;
        if !self.overflow {
            self.token.try_reserve(bytes.len())?;
            self.token.extend_from_slice(bytes);
        }
        Ok(())
    }

    fn flush_high(&mut self) -> Result<(), Error> {
        if self.high.take().is_some() {
            self.append("�".as_bytes())?;
        }
        Ok(())
    }

    fn decode(&mut self, len: usize) -> Result<(), Error> {
        let unit = &self.escape[..len];
        let mut buf = [0; 4];
        let mut bits = self.high.unwrap_or(0);
        let result = reader::string_unit(
            &mut SliceLexer::new(unit),
            &mut bits,
            &mut buf,
            StringPolicy::default(),
        );
        // string_unit retains high bits across calls. JsonSax requires an
        // adjacent pair and substitutes U+FFFD for either unmatched half.
        if len == 6 && unit[2].eq_ignore_ascii_case(&b'd') {
            match unit[3].to_ascii_lowercase() {
                b'8' | b'9' | b'a' | b'b' => {
                    self.flush_high()?;
                    self.high = Some(bits);
                    return Ok(());
                }
                b'c'..=b'f' => {
                    if self.high.take().is_none() {
                        return self.append("�".as_bytes());
                    }
                }
                _ => {}
            }
        }
        self.flush_high()?;
        match result {
            Ok(n) => self.append(&buf[..n]),
            Err(_) if len == 2 => self.append(&[b'\\', self.escape[1]]),
            Err(_) => Err(Error::Invalid),
        }
    }

    fn emit(&mut self, kind: Kind, sink: &mut impl Events) -> Result<(), Error> {
        if !self.overflow {
            sink.token(kind, &self.token)?;
        }
        self.token.clear();
        self.overflow = false;
        self.scan = Scan::Idle;
        self.value = false;
        Ok(())
    }

    fn step(&mut self, b: u8, sink: &mut impl Events) -> Result<(), Error> {
        use Scan::*;
        match self.scan {
            Idle => {}
            Literal(rest, kind) => {
                if b != rest[0] {
                    return Err(Error::Invalid);
                }
                if rest.len() == 1 {
                    return self.emit(kind, sink);
                }
                self.scan = Literal(&rest[1..], kind);
                return Ok(());
            }
            Number => {
                if matches!(b, b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E') {
                    return self.append(&[b]);
                }
                self.emit(Kind::Number, sink)?;
                // The delimiter belongs to the next token.
            }
            String(kind) => {
                if b == b'\\' {
                    self.scan = Escape(kind);
                    return Ok(());
                }
                self.flush_high()?;
                return if b == b'"' {
                    self.emit(kind, sink)
                } else {
                    self.append(&[b])
                };
            }
            Escape(kind) => {
                self.escape[..2].copy_from_slice(&[b'\\', b]);
                if b == b'u' {
                    self.scan = Unicode(kind, 2);
                    return Ok(());
                }
                self.scan = String(kind);
                return self.decode(2);
            }
            Unicode(kind, index) => {
                if !b.is_ascii_hexdigit() {
                    return Err(Error::Invalid);
                }
                self.escape[index] = b;
                if index == 5 {
                    self.scan = String(kind);
                    return self.decode(6);
                }
                self.scan = Unicode(kind, index + 1);
                return Ok(());
            }
        }

        let value = self.value || self.arrays & 1 != 0;
        match b {
            b'{' | b'[' => {
                if self.depth == DEPTH {
                    return Err(Error::Invalid);
                }
                self.depth += 1;
                self.arrays = self.arrays << 1 | u32::from(b == b'[');
                sink.open(b == b'{');
                self.value = false;
            }
            b'}' | b']' => {
                sink.close(b == b'}')?;
                self.depth = self.depth.saturating_sub(1);
                self.arrays >>= 1;
                self.value = false;
            }
            b':' | b',' => self.value = b == b':',
            b'"' => self.scan = String(if value { Kind::String } else { Kind::Key }),
            b't' if value => self.scan = Literal(b"rue", Kind::Bool(true)),
            b'f' if value => self.scan = Literal(b"alse", Kind::Bool(false)),
            b'n' if value => self.scan = Literal(b"ull", Kind::Null),
            b'-' | b'0'..=b'9' if value => {
                self.scan = Number;
                self.append(&[b])?;
            }
            _ => {}
        }
        Ok(())
    }
}
