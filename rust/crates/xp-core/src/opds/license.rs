//! OPDS keeps the original document for fulfilment. Only the provider and
//! prompt survive parsing. Presence flags follow the last matching string.
#![forbid(unsafe_code)]
use super::{
    assign,
    json::sax::{Events, Sax},
    Error, Vec,
};
use crate::json::reader::Kind;

#[derive(Default)]
pub struct License {
    pub provider: Vec<u8>,
    pub hint: Vec<u8>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Field {
    #[default]
    Other,
    Id,
    Provider,
    Encryption,
    Content,
    User,
    Value,
    Check,
    Hint,
}

#[derive(Default)]
struct Fields {
    pending: Field,
    parents: [Field; 3],
    depth: usize,
    id: bool,
    encrypted: bool,
    check: bool,
    license: License,
}

impl Events for Fields {
    fn open(&mut self, _: bool) {
        if let Some(parent) = self.parents.get_mut(self.depth) {
            *parent = self.pending;
        }
        self.pending = Field::Other;
        self.depth += 1;
    }

    fn close(&mut self, _: bool) -> Result<(), Error> {
        self.depth = self.depth.saturating_sub(1);
        Ok(())
    }

    fn token(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), Error> {
        use Field::*;
        match kind {
            Kind::Key => {
                // The SDK compares NUL-terminated keys. All names fit its 31-byte limit.
                self.pending = match bytes.split(|b| *b == 0).next().unwrap_or_default() {
                    b"id" => Id,
                    b"provider" => Provider,
                    b"encryption" => Encryption,
                    b"content_key" => Content,
                    b"user_key" => User,
                    b"encrypted_value" => Value,
                    b"key_check" => Check,
                    b"text_hint" => Hint,
                    _ => Other,
                };
            }
            Kind::String => match (self.depth, self.parents, self.pending) {
                (1, _, Id) => self.id = !bytes.is_empty(),
                (1, _, Provider) => assign(&mut self.license.provider, bytes, 256)?,
                (3, [_, Encryption, Content], Value) => self.encrypted = !bytes.is_empty(),
                (3, [_, Encryption, User], Check) => self.check = !bytes.is_empty(),
                (3, [_, Encryption, User], Hint) => assign(&mut self.license.hint, bytes, 512)?,
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
}

impl License {
    pub fn parse(input: &[u8]) -> Result<Self, Error> {
        let mut fields = Fields::default();
        // The original checks hasError after feed, without requiring closed
        // containers or flushing the final token at EOF.
        Sax::default().write(input, &mut fields)?;
        if fields.id && fields.encrypted && fields.check {
            Ok(fields.license)
        } else {
            Err(Error::Invalid)
        }
    }
}

// The device service accepts whitespace and skips '=' anywhere.
pub fn decode(input: &[u8], output: &mut [u8]) -> Option<usize> {
    let mut bits = 0;
    let mut acc = 0u32;
    let mut used = 0;
    for &b in input {
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = acc << 6 | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            *output.get_mut(used)? = (acc >> bits) as u8;
            used += 1;
        }
    }
    Some(used)
}
