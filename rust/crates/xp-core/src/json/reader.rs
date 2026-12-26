#![forbid(unsafe_code)]
//! Streaming JSON events. Stage application updates until the whole document succeeds.
use hifijson::{escape::Lex as _, num::Lex as _, token::Lex as _};
pub use hifijson::{Read, SliceLexer};

pub const MAX_DEPTH: usize = 10;
/// The released ArduinoJson StringNode stores decoded length in sixteen bits.
pub const MAX_RETAINED_STRING_BYTES: usize = u16::MAX as usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Object,
    Array,
    Key,
    String,
    Number,
    Bool(bool),
    Null,
}

#[derive(Clone, Copy, Default)]
pub struct StringPolicy {
    pub raw_controls: bool,
    pub non_utf8: bool,
    pub retained: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Syntax,
    Incomplete,
    Depth,
    Limit,
    Sink,
}

/// Offsets are relative to the beginning of the input. End offsets are exclusive.
pub trait Visitor {
    fn begin(&mut self, kind: Kind, start: usize) -> Result<StringPolicy, Error>;
    fn text(&mut self, decoded: &[u8]) -> Result<(), Error>;
    fn end(&mut self, kind: Kind, end: usize) -> Result<(), Error>;
}

struct Input<R> {
    source: R,
    offset: usize,
}

impl<R: Read> Read for Input<R> {
    fn peek_next(&mut self) -> Option<u8> {
        self.source.peek_next()
    }
    fn take_next(&mut self) -> Option<u8> {
        let byte = self.source.take_next()?;
        self.offset += 1;
        Some(byte)
    }
}

/// Decode one character from inside an open JSON string. A closing quote returns zero.
pub fn string_unit<R: Read>(
    input: &mut R,
    high_bits: &mut u32,
    buf: &mut [u8; 4],
    policy: StringPolicy,
) -> Result<usize, Error> {
    while let Some(byte) = input.take_next() {
        match byte {
            b'"' => return Ok(0),
            b'\\' => {
                let esc = input.take_next().ok_or(Error::Incomplete)?;
                let ch = if esc == b'u' {
                    let code = input.hex::<u16>().map_err(|e| match e {
                        hifijson::escape::Error::Eof => Error::Incomplete,
                        _ => Error::Syntax,
                    })? as u32;
                    // ArduinoJson's Utf16 decoder retains the last high surrogate's bits.
                    match code {
                        0xd800..=0xdbff => {
                            *high_bits = (code & 0x3ff) << 10;
                            continue;
                        }
                        0xdc00..=0xdfff => char::from_u32(0x10000 + *high_bits + (code & 0x3ff)),
                        _ => char::from_u32(code),
                    }
                    .ok_or(Error::Syntax)?
                } else {
                    input.escape(esc).map_err(|_| Error::Syntax)?
                };
                return Ok(ch.encode_utf8(buf).len());
            }
            0..=31 if !(policy.raw_controls && matches!(byte, 1..=7 | 11 | 14..=31)) => {
                return Err(Error::Syntax);
            }
            128..=255 if !policy.non_utf8 => {
                let len = match byte {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => return Err(Error::Syntax),
                };
                buf[0] = byte;
                for next in &mut buf[1..len] {
                    *next = input.take_next().ok_or(Error::Incomplete)?;
                }
                core::str::from_utf8(&buf[..len]).map_err(|_| Error::Syntax)?;
                return Ok(len);
            }
            _ => {
                buf[0] = byte;
                return Ok(1);
            }
        }
    }
    Err(Error::Incomplete)
}

fn string<R: Read>(
    input: &mut R,
    visitor: &mut impl Visitor,
    policy: StringPolicy,
) -> Result<(), Error> {
    let mut length = 0;
    let mut high_bits = 0;
    let mut buf = [0; 4];
    loop {
        let len = string_unit(input, &mut high_bits, &mut buf, policy)?;
        if len == 0 {
            return Ok(());
        }
        length += len;
        if policy.retained && length > MAX_RETAINED_STRING_BYTES {
            return Err(Error::Limit);
        }
        visitor.text(&buf[..len])?;
    }
}

#[derive(Clone, Copy)]
enum State {
    Value,
    FirstKey,
    Key,
    FirstElement,
    AfterValue,
}

/// Parses exactly one document. For fallible streams, also check the adapter's I/O error.
pub fn document<R: Read>(source: R, limit: usize, visitor: &mut impl Visitor) -> Result<(), Error> {
    parse(source, limit.min(MAX_DEPTH), visitor, true).map(|_| ())
}

/// Validate a verbatim license inside the SDK parser's existing nesting limit.
pub fn sdk_document(
    source: SliceLexer<'_>,
    limit: usize,
    visitor: &mut impl Visitor,
) -> Result<(), Error> {
    parse(source, limit.min(u32::BITS as usize), visitor, true).map(|_| ())
}

/// Parse one value and return the end offset, leaving following bytes unexamined.
pub fn value<R: Read>(source: R, limit: usize, visitor: &mut impl Visitor) -> Result<usize, Error> {
    parse(source, limit.min(MAX_DEPTH), visitor, false)
}

fn parse<R: Read>(
    source: R,
    limit: usize,
    visitor: &mut impl Visitor,
    exact: bool,
) -> Result<usize, Error> {
    let mut input = Input { source, offset: 0 };
    let mut objects = 0u32;
    let mut depth = 0;
    let mut state = State::Value;
    loop {
        if matches!(state, State::AfterValue) && depth == 0 {
            return if !exact || input.ws_peek().is_none() {
                Ok(input.offset)
            } else {
                Err(Error::Syntax)
            };
        }
        let next = input.ws_peek().ok_or(Error::Incomplete)?;
        let start = input.offset;
        match state {
            State::FirstKey if next == b'}' => {}
            State::FirstElement if next == b']' => {}
            State::FirstKey | State::Key => {
                if input.take_next() != Some(b'"') {
                    return Err(Error::Syntax);
                }
                let policy = visitor.begin(Kind::Key, start)?;
                string(&mut input, visitor, policy)?;
                visitor.end(Kind::Key, input.offset)?;
                if input.expect(|s| s.ws_peek(), b':').is_none() {
                    return Err(Error::Syntax);
                }
                state = State::Value;
                continue;
            }
            State::AfterValue => {
                let object = objects & (1 << (depth - 1)) != 0;
                if next == b',' {
                    input.take_next();
                    state = if object { State::Key } else { State::Value };
                    continue;
                }
                if next != if object { b'}' } else { b']' } {
                    return Err(Error::Syntax);
                }
            }
            State::Value | State::FirstElement => {
                let kind = match next {
                    b'{' => Kind::Object,
                    b'[' => Kind::Array,
                    b'"' => Kind::String,
                    b'-' | b'0'..=b'9' => Kind::Number,
                    b'n' | b't' | b'f' => input
                        .null_or_bool()
                        .ok_or(Error::Syntax)?
                        .map_or(Kind::Null, Kind::Bool),
                    _ => return Err(Error::Syntax),
                };
                let policy = visitor.begin(kind, start)?;
                match kind {
                    Kind::Object | Kind::Array => {
                        if depth == limit {
                            return Err(Error::Depth);
                        }
                        input.take_next();
                        let bit = 1 << depth;
                        if kind == Kind::Object {
                            objects |= bit;
                        } else {
                            objects &= !bit;
                        }
                        depth += 1;
                        state = if kind == Kind::Object {
                            State::FirstKey
                        } else {
                            State::FirstElement
                        };
                        continue;
                    }
                    Kind::String => {
                        input.take_next();
                        string(&mut input, visitor, policy)?;
                    }
                    Kind::Number => {
                        input.num_ignore().validate().map_err(|_| Error::Syntax)?;
                    }
                    _ => {}
                }
                visitor.end(kind, input.offset)?;
                state = State::AfterValue;
                continue;
            }
        }
        input.take_next();
        depth -= 1;
        let kind = if objects & (1 << depth) != 0 {
            Kind::Object
        } else {
            Kind::Array
        };
        visitor.end(kind, input.offset)?;
        state = State::AfterValue;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hifijson::IterLexer;

    #[derive(Default)]
    struct Probe {
        text: [u8; 32],
        used: usize,
        legacy_value: bool,
    }
    impl Visitor for Probe {
        fn begin(&mut self, kind: Kind, _: usize) -> Result<StringPolicy, Error> {
            if matches!(kind, Kind::String | Kind::Key) {
                self.used = 0;
            }
            let legacy = kind == Kind::String && self.legacy_value;
            self.legacy_value = false;
            Ok(StringPolicy {
                raw_controls: legacy,
                non_utf8: legacy,
                retained: true,
            })
        }
        fn text(&mut self, bytes: &[u8]) -> Result<(), Error> {
            let n = self.used + bytes.len();
            self.text
                .get_mut(self.used..n)
                .ok_or(Error::Sink)?
                .copy_from_slice(bytes);
            self.used = n;
            Ok(())
        }
        fn end(&mut self, kind: Kind, _: usize) -> Result<(), Error> {
            if kind == Kind::Key {
                self.legacy_value = &self.text[..self.used] == b"path";
            }
            Ok(())
        }
    }

    #[test]
    fn every_prefix_and_reader_adapter() {
        let wire = br#"{"a":[1.03e-2,false,true,null,{"b":"\uD83D\uDE42"}]}"#;
        for n in 0..=wire.len() {
            let mut probe = Probe::default();
            let bytes = &wire[..n];
            let success = n == wire.len();
            assert_eq!(
                document(SliceLexer::new(bytes), 3, &mut probe).is_ok(),
                success
            );
            let iter = bytes.iter().copied().map(Ok::<_, ()>);
            assert_eq!(
                document(IterLexer::new(iter), 3, &mut probe).is_ok(),
                success
            );
            if success {
                assert_eq!(&probe.text[..probe.used], "🙂".as_bytes());
            }
        }
        assert_eq!(
            document(SliceLexer::new(wire), 2, &mut Probe::default()),
            Err(Error::Depth)
        );
    }

    #[test]
    fn entire_store_cap_with_many_unretained_values() {
        // 24,999 scalars fit a 49,999-byte file. The parser has ten container slots.
        let bytes = core::iter::once(b'[')
            .chain((0..24_998).flat_map(|_| [b'0', b',']))
            .chain([b'0', b']']);
        assert_eq!(bytes.clone().count(), 49_999);
        let lexer = IterLexer::new(bytes.map(Ok::<_, ()>));
        assert_eq!(document(lexer, 10, &mut Probe::default()), Ok(()));
    }

    #[test]
    fn strict_grammar_and_released_string_exceptions() {
        let parse = |b: &[u8]| document(SliceLexer::new(b), 10, &mut Probe::default());
        for bad in [
            b"1." as &[u8],
            b"+1",
            b"1e+",
            b"00",
            b"1 2",
            b"[1,]",
            b"{'x':1}",
            b"{\"x\":false,}",
            b"{\"x\":\"\\q\"}",
            b"{\"ignored\":\"\xff\"}",
            b"\"\xc0\x80\"",
            b"{\"path\":\"\n\"}",
            b"{\"path\":\"\0\"}",
        ] {
            assert_eq!(parse(bad), Err(Error::Syntax), "{bad:?}");
        }
        assert!(parse(b"{\"path\":\"\xff\x01\x1f\"}").is_ok());
        assert!(
            parse(b"1.0000000000000000000000000000000000000000000000000000000000000000000000")
                .is_ok()
        );
    }
}
