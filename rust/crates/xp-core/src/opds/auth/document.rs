#![forbid(unsafe_code)]
//! OpdsAuthDoc consumes JSON events even if a later token fails. The client
//! reads the completed fields independently of the parser's return value.
use super::super::{assign, contains, MAX_HREF};
use super::{Error, Vec};
use core::mem::take;

#[derive(Default)]
pub struct Document {
    pub basic: bool,
    pub password: bool,
    pub implicit: bool,
    pub token_url: Vec<u8>,
    pub refresh_url: Vec<u8>,
    pub implicit_url: Vec<u8>,
}

#[derive(Default)]
struct Link {
    authenticate: bool,
    refresh: bool,
    href: Vec<u8>,
}

#[derive(Default)]
struct Parser {
    doc: Document,
    current: Document,
    link: Link,
    depth: u8,
    auth: u8,
    object: u8,
    links: bool,
    item: u8,
    key: Key,
}

#[derive(Default, PartialEq)]
enum Key {
    Authentication,
    Links,
    Href,
    Rel,
    Type,
    #[default]
    Other,
}

fn c_string(s: &[u8]) -> &[u8] {
    s.split(|&b| b == 0).next().unwrap_or_default()
}

impl Parser {
    fn event(&mut self, event: Event) -> Result<(), Error> {
        match event {
            Event::Key(key) => {
                self.key = match c_string(key) {
                    b"authentication" => Key::Authentication,
                    b"links" => Key::Links,
                    b"href" => Key::Href,
                    b"rel" => Key::Rel,
                    b"type" => Key::Type,
                    _ => Key::Other,
                };
            }
            Event::String(s) => {
                if self.item != 0 && (self.depth == self.item || self.depth == self.item + 1) {
                    if self.key == Key::Href && self.depth == self.item {
                        assign(&mut self.link.href, s, MAX_HREF)?;
                    } else if self.key == Key::Rel {
                        self.link.authenticate |= c_string(s) == b"authenticate";
                        self.link.refresh |= c_string(s) == b"refresh";
                    }
                } else if self.object != 0 && self.depth == self.object && self.key == Key::Type {
                    let s = c_string(s);
                    self.current.basic |= contains(s, b"auth/basic");
                    self.current.password |= contains(s, b"auth/oauth/password");
                    self.current.implicit |= contains(s, b"auth/oauth/implicit");
                }
            }
            Event::Object => {
                self.depth += 1;
                if self.auth != 0 && self.depth == self.auth + 1 && self.object == 0 {
                    self.object = self.depth;
                    self.current = Document::default();
                } else if self.links && self.item == 0 && self.depth == self.object + 2 {
                    self.item = self.depth;
                    self.link = Link::default();
                }
                self.key = Key::Other;
            }
            Event::EndObject => {
                if self.item != 0 && self.depth == self.item {
                    if self.link.authenticate && self.current.token_url.is_empty() {
                        self.current.token_url = take(&mut self.link.href);
                    } else if self.link.refresh && self.current.refresh_url.is_empty() {
                        self.current.refresh_url = take(&mut self.link.href);
                    }
                    self.item = 0;
                } else if self.object != 0 && self.depth == self.object {
                    self.commit()?;
                    self.object = 0;
                }
                self.depth = self.depth.saturating_sub(1);
                self.key = Key::Other;
            }
            Event::Array => {
                self.depth += 1;
                if self.auth == 0 && self.depth == 2 && self.key == Key::Authentication {
                    self.auth = self.depth;
                } else if self.object != 0
                    && self.depth == self.object + 1
                    && self.key == Key::Links
                {
                    self.links = true;
                }
            }
            Event::EndArray => {
                if self.depth == self.auth {
                    self.auth = 0;
                }
                if self.depth == self.object + 1 {
                    self.links = false;
                }
                self.depth = self.depth.saturating_sub(1);
                self.key = Key::Other;
            }
        }
        Ok(())
    }

    fn commit(&mut self) -> Result<(), Error> {
        let d = &mut self.doc;
        let c = &mut self.current;
        d.basic |= c.basic;
        d.password |= c.password;
        d.implicit |= c.implicit;
        if c.implicit && d.implicit_url.is_empty() {
            if c.password {
                assign(&mut d.implicit_url, &c.token_url, MAX_HREF)?;
            } else {
                d.implicit_url = take(&mut c.token_url);
            }
        }
        if c.password {
            if d.token_url.is_empty() {
                d.token_url = take(&mut c.token_url);
            }
            if d.refresh_url.is_empty() {
                d.refresh_url = take(&mut c.refresh_url);
            }
        }
        Ok(())
    }
}

/// The 401 probe passes only the first 8192 bytes. Keep that capture limit
/// at the caller, as the standalone SDK parser accepts larger inputs.
pub fn document(bytes: &[u8]) -> Result<(bool, Document), Error> {
    let mut p = Parser::default();
    let valid = scan(bytes, |event| p.event(event))?;
    let d = p.doc;
    Ok((valid && (d.basic || d.password || d.implicit), d))
}

/// Token responses count object depth only. A matching key stays armed
/// until the next string or key, including across array boundaries.
pub fn string_field(bytes: &[u8], field: &[u8]) -> Result<(bool, Vec<u8>), Error> {
    let mut depth = 0u8;
    let mut matches = false;
    let mut found = false;
    let mut value = Vec::new();
    let valid = scan(bytes, |event| {
        match event {
            Event::Object => depth = depth.wrapping_add(1),
            Event::EndObject => depth = depth.saturating_sub(1),
            Event::Key(k) => matches = depth == 1 && c_string(k) == c_string(field),
            Event::String(s) => {
                if matches && !found {
                    assign(&mut value, s, MAX_STRING)?;
                    found = true;
                }
                matches = false;
            }
            Event::Array | Event::EndArray => {}
        }
        Ok(())
    })?;
    Ok((valid && found, value))
}

enum Event<'a> {
    Object,
    EndObject,
    Array,
    EndArray,
    Key(&'a [u8]),
    String(&'a [u8]),
}

// StreamingJsonParser emits no event for overflowing keys or values and
// doesn't finalize at EOF. A truncated token is different from bad syntax.
const MAX_STRING: usize = 2047;

fn scan(mut input: &[u8], mut emit: impl FnMut(Event) -> Result<(), Error>) -> Result<bool, Error> {
    let mut arrays = [false; 32];
    let mut depth = 0;
    let mut value = false;
    let mut scratch = Vec::new();
    while let Some((&b, rest)) = input.split_first() {
        input = rest;
        let is_value = value || (depth > 0 && arrays[depth - 1]);
        match b {
            b'{' | b'[' => {
                if depth == arrays.len() {
                    return Ok(false);
                }
                arrays[depth] = b == b'[';
                depth += 1;
                emit(if b == b'[' {
                    Event::Array
                } else {
                    Event::Object
                })?;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                emit(if b == b']' {
                    Event::EndArray
                } else {
                    Event::EndObject
                })?;
            }
            b'"' => {
                match string(&mut input, &mut scratch) {
                    Ok(false) => break,
                    Err(Error::Invalid) => return Ok(false),
                    Err(e) => return Err(e),
                    Ok(true) => {}
                }
                if scratch.len() <= MAX_STRING {
                    emit(if is_value {
                        Event::String(&scratch)
                    } else {
                        Event::Key(&scratch)
                    })?;
                }
            }
            b't' | b'f' | b'n' if is_value => {
                let tail: &[u8] = match b {
                    b't' => b"rue",
                    b'f' => b"alse",
                    _ => b"ull",
                };
                let n = tail.len().min(input.len());
                if input[..n] != tail[..n] {
                    return Ok(false);
                }
                input = &input[n..];
            }
            b'-' | b'0'..=b'9' if is_value => {
                while matches!(
                    input.first(),
                    Some(b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E')
                ) {
                    input = &input[1..];
                }
            }
            b':' => {
                value = true;
                continue;
            }
            b',' => {}
            _ => continue,
        }
        value = false;
    }
    Ok(true)
}

fn string(input: &mut &[u8], out: &mut Vec<u8>) -> Result<bool, Error> {
    out.clear();
    let mut high: Option<u32> = None;
    let mut append = |s: &[u8]| -> Result<(), Error> {
        let n = s.len().min(MAX_STRING + 1 - out.len());
        out.try_reserve(n)?;
        out.extend_from_slice(&s[..n]);
        Ok(())
    };
    while let Some((&b, rest)) = input.split_first() {
        *input = rest;
        if let Some(rest) = input.strip_prefix(b"u").filter(|_| b == b'\\') {
            let mut code = 0;
            for &digit in rest.iter().take(4) {
                code = code * 16 + (digit as char).to_digit(16).ok_or(Error::Invalid)?;
            }
            if rest.len() < 4 {
                return Ok(false);
            }
            *input = &rest[4..];
            if let Some(prev) = high.take() {
                if (0xdc00..=0xdfff).contains(&code) {
                    code = 0x10000 + ((prev - 0xd800) << 10) + code - 0xdc00;
                } else {
                    append("�".as_bytes())?;
                }
            }
            if (0xd800..=0xdbff).contains(&code) {
                high = Some(code);
            } else {
                append(
                    char::from_u32(code)
                        .unwrap_or(char::REPLACEMENT_CHARACTER)
                        .encode_utf8(&mut [0; 4])
                        .as_bytes(),
                )?;
            }
            continue;
        }
        if high.take().is_some() {
            append("�".as_bytes())?;
        }
        match b {
            b'"' => return Ok(true),
            b'\\' => {
                let Some((&esc, rest)) = input.split_first() else {
                    break;
                };
                *input = rest;
                let byte = match esc {
                    b'b' => 8,
                    b'f' => 12,
                    b'r' => 13,
                    b'n' => 10,
                    b't' => 9,
                    b'"' | b'\\' | b'/' => esc,
                    _ => {
                        append(b"\\")?;
                        esc
                    }
                };
                append(&[byte])?;
            }
            _ => append(&[b])?,
        }
    }
    Ok(false)
}
