//! Offset-based views into a bounded byte source, including the font manifest SD file.
use core::{cell::Cell, ffi::c_void};
#[path = "json/window.rs"]
mod window;
use window::Window;

use xp_core::json::reader::{self, Error, Kind, Read, StringPolicy, Visitor};

#[repr(C)]
pub struct Source {
    ctx: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, usize, *mut u8, usize) -> bool,
    pub(crate) size: usize,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Span {
    pub(crate) begin: usize,
    pub(crate) end: usize,
    pub(crate) kind: u32,
}

impl Span {
    pub(super) fn kind(k: Kind) -> u32 {
        match k {
            Kind::Object => 1,
            Kind::Array => 2,
            Kind::String | Kind::Key => 3,
            Kind::Number => 4,
            Kind::Bool(true) => 5,
            Kind::Bool(false) => 6,
            Kind::Null => 7,
        }
    }
}

pub(crate) struct Reader<'a> {
    source: &'a Source,
    window: Cell<Window>,
}

impl Source {
    pub(crate) fn reader(&self) -> Reader<'_> {
        Reader {
            source: self,
            window: Cell::new(Window::new()),
        }
    }
}

impl Reader<'_> {
    pub(crate) fn size(&self) -> usize {
        self.source.size
    }

    fn read(&self, offset: usize, out: &mut [u8]) -> bool {
        // Two streams can alternate reads when comparing strings. Only one
        // refill runs at a time and no caller retains a slice of the window.
        let mut window = self.window.take();
        let ok = window.read(self.size(), offset, out, |at, buf| {
            // SAFETY: the reader borrows the open file for both passes.
            // The HAL writes at most the requested number of bytes.
            unsafe { (self.source.read)(self.source.ctx, at, buf.as_mut_ptr(), buf.len()) }
        });
        self.window.set(window);
        ok
    }
}

struct Stream<'a> {
    source: &'a Reader<'a>,
    offset: usize,
    end: usize,
    buffer: [u8; 128],
    at: usize,
    len: usize,
    failed: bool,
}
impl<'a> Stream<'a> {
    fn new(source: &'a Reader<'a>, span: Span) -> Self {
        Self {
            source,
            offset: span.begin,
            end: span.end,
            buffer: [0; 128],
            at: 0,
            len: 0,
            failed: span.end > source.size() || span.begin > span.end,
        }
    }
}
impl Read for &mut Stream<'_> {
    fn peek_next(&mut self) -> Option<u8> {
        if self.failed || self.offset >= self.end {
            return None;
        }
        if self.at == self.len {
            self.len = self.buffer.len().min(self.end - self.offset);
            self.at = 0;
            if !self.source.read(self.offset, &mut self.buffer[..self.len]) {
                self.failed = true;
                return None;
            }
        }
        Some(self.buffer[self.at])
    }
    fn take_next(&mut self) -> Option<u8> {
        let byte = self.peek_next()?;
        self.at += 1;
        self.offset += 1;
        Some(byte)
    }
}

// An object scan retains just the last matching immediate member.
#[derive(Default)]
pub(super) struct Select<'a> {
    key: Option<&'a [u8]>,
    pub(super) result: Span,
    level: usize,
    key_pos: Option<usize>,
    matched: bool,
    capture: bool,
    retained_strings: bool,
    pub(super) legacy_strings: bool,
}

impl Select<'_> {
    pub(super) fn for_borrowed_value(legacy_strings: bool) -> Self {
        Self {
            legacy_strings,
            ..Self::default()
        }
    }
}

impl Visitor for Select<'_> {
    fn begin(&mut self, kind: Kind, start: usize) -> Result<StringPolicy, Error> {
        if self.level == 1 && kind == Kind::Key {
            self.key_pos = Some(0);
            self.matched = false;
        } else if (self.level == 0 && self.key.is_none()) || (self.level == 1 && self.matched) {
            self.result = Span {
                begin: start,
                end: 0,
                kind: Span::kind(kind),
            };
            self.capture = true;
            self.matched = false;
        }
        if matches!(kind, Kind::Object | Kind::Array) {
            self.level += 1;
        }
        Ok(StringPolicy {
            retained: self.retained_strings,
            raw_controls: self.legacy_strings,
            non_utf8: self.legacy_strings,
        })
    }
    fn text(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if let (Some(key), Some(pos)) = (self.key, self.key_pos) {
            self.key_pos = key
                .get(pos..)
                .filter(|rest| rest.starts_with(bytes))
                .map(|_| pos + bytes.len());
        }
        Ok(())
    }
    fn end(&mut self, kind: Kind, end: usize) -> Result<(), Error> {
        if matches!(kind, Kind::Object | Kind::Array) {
            self.level -= 1;
        }
        if kind == Kind::Key && self.level == 1 {
            self.matched = self.key.is_some() && self.key_pos.take() == self.key.map(|k| k.len());
        } else if self.capture && self.level == usize::from(self.key.is_some()) {
            self.result.end = end;
            self.capture = false;
        }
        Ok(())
    }
}

pub(crate) fn document(source: &Reader<'_>, depth: u32, root: &mut Span) -> bool {
    let mut input = Stream::new(
        source,
        Span {
            begin: 0,
            end: source.size(),
            kind: 0,
        },
    );
    let mut query = Select::default();
    if reader::document(&mut input, depth as usize, &mut query).is_err() || input.failed {
        return false;
    }
    *root = query.result;
    true
}

pub(crate) fn member(source: &Reader<'_>, object: Span, key: &[u8], member: &mut Span) -> bool {
    *member = Span::default();
    if object.kind != 1 {
        return true;
    }
    let mut input = Stream::new(source, object);
    let mut query = Select {
        key: Some(key),
        ..Select::default()
    };
    if reader::document(&mut input, reader::MAX_DEPTH, &mut query).is_err() || input.failed {
        return false;
    }
    if query.result.kind != 0 {
        query.result.begin += object.begin;
        query.result.end += object.begin;
        *member = query.result;
    }
    true
}

pub(crate) fn element(
    source: &Reader<'_>,
    array: Span,
    cursor: &mut usize,
    element: &mut Span,
) -> bool {
    *element = Span::default();
    if array.kind != 2 {
        return true;
    }
    let mut input = Stream::new(
        source,
        Span {
            begin: (*cursor).max(array.begin.saturating_add(1)),
            ..array
        },
    );
    let mut stream = &mut input;
    loop {
        match stream.peek_next() {
            Some(b',' | b' ' | b'\n' | b'\t' | b'\r') => {
                stream.take_next();
            }
            Some(b']') => return true,
            None => return false,
            _ => break,
        }
    }
    let start = stream.offset;
    let mut query = Select::default();
    if reader::value(&mut *stream, reader::MAX_DEPTH, &mut query).is_err() || stream.failed {
        return false;
    }
    *cursor = stream.offset;
    *element = Span {
        begin: start,
        end: *cursor,
        kind: query.result.kind,
    };
    true
}

struct Text<'a> {
    dest: Option<&'a mut [u8]>,
    used: usize,
    terminated: bool,
}
impl Visitor for Text<'_> {
    fn begin(&mut self, _: Kind, _: usize) -> Result<StringPolicy, Error> {
        Ok(StringPolicy {
            retained: true,
            ..StringPolicy::default()
        })
    }
    fn text(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.terminated {
            return Ok(());
        }
        let count = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        self.terminated = count != bytes.len();
        let end = self.used + count;
        if let Some(dst) = self.dest.as_mut() {
            dst.get_mut(self.used..end)
                .ok_or(Error::Sink)?
                .copy_from_slice(&bytes[..count]);
        }
        self.used = end;
        Ok(())
    }
    fn end(&mut self, _: Kind, _: usize) -> Result<(), Error> {
        Ok(())
    }
}

pub(crate) fn cstring(
    source: &Reader<'_>,
    string: Span,
    dest: Option<&mut [u8]>,
    length: &mut usize,
) -> bool {
    *length = 0;
    if string.kind != 3 {
        return true;
    }
    let mut text = Text {
        dest,
        used: 0,
        terminated: false,
    };
    let mut input = Stream::new(source, string);
    if reader::document(&mut input, reader::MAX_DEPTH, &mut text).is_err() || input.failed {
        return false;
    }
    *length = text.used;
    true
}

pub(crate) fn uint32(source: &Reader<'_>, number: Span, out: &mut u32) -> bool {
    if number.kind != 4 {
        return false;
    }
    let mut input = Stream::new(source, number);
    let mut stream = &mut input;
    let negative = stream.peek_next() == Some(b'-');
    if negative {
        stream.take_next();
    }
    let mut value = 0u32;
    while let Some(byte) = stream.take_next() {
        if !byte.is_ascii_digit() {
            return false;
        }
        let Some(n) = value
            .checked_mul(10)
            .and_then(|n| n.checked_add(u32::from(byte - b'0')))
        else {
            return false;
        };
        value = n;
    }
    if stream.failed || (negative && value != 0) {
        return false;
    }
    *out = value;
    true
}

pub(crate) fn text_equal(source: &Reader<'_>, a: Span, b: Span, equal: &mut bool) -> bool {
    *equal = false;
    if a.kind != 3 || b.kind != 3 {
        return true;
    }
    let mut left = Stream::new(source, a);
    let mut right = Stream::new(source, b);
    let mut left = &mut left;
    let mut right = &mut right;
    if left.take_next() != Some(b'"') || right.take_next() != Some(b'"') {
        return false;
    }
    let (mut lh, mut rh) = (0, 0);
    let (mut lb, mut rb) = ([0; 4], [0; 4]);
    loop {
        let Ok(l) = reader::string_unit(&mut left, &mut lh, &mut lb, StringPolicy::default())
        else {
            return false;
        };
        let Ok(r) = reader::string_unit(&mut right, &mut rh, &mut rb, StringPolicy::default())
        else {
            return false;
        };
        let lend = l == 0 || lb[0] == 0;
        let rend = r == 0 || rb[0] == 0;
        if lend || rend {
            *equal = lend && rend;
            return true;
        }
        if lb[..l] != rb[..r] {
            return true;
        }
    }
}

// The C++ host tests still query raw sources. The firmware borrows one
// Reader for all queries on the open manifest.
#[cfg(not(target_os = "none"))]
#[path = "json/host.rs"]
mod host;

/// A validated in-memory value. Lookup keeps the last duplicate and borrows its wire bytes.
#[derive(Clone, Copy)]
pub(crate) struct Value<'a> {
    pub legacy_strings: bool,
    pub kind: Kind,
    pub bytes: &'a [u8],
}

impl<'a> Value<'a> {
    pub(super) fn from_span(input: &'a [u8], span: Span) -> Self {
        let kind = match span.kind {
            1 => Kind::Object,
            2 => Kind::Array,
            3 => Kind::String,
            4 => Kind::Number,
            5 => Kind::Bool(true),
            6 => Kind::Bool(false),
            _ => Kind::Null,
        };
        Self {
            legacy_strings: false,
            kind,
            bytes: &input[span.begin..span.end],
        }
    }
    pub(super) fn subvalue(self, bytes: &'a [u8], span: Span) -> Self {
        Self {
            legacy_strings: self.legacy_strings,
            ..Self::from_span(bytes, span)
        }
    }
    pub(super) fn string_policy(self) -> StringPolicy {
        StringPolicy {
            non_utf8: self.legacy_strings,
            raw_controls: self.legacy_strings,
            retained: false,
        }
    }
    pub fn parse(input: &'a [u8], depth: usize) -> Result<Self, Error> {
        let mut select = Select {
            retained_strings: true,
            ..Select::default()
        };
        reader::document(reader::SliceLexer::new(input), depth, &mut select)?;
        let root = Self::from_span(input, select.result);
        root.check_pool_limit()?;
        Ok(root)
    }
    pub fn member(self, key: &[u8]) -> Self {
        if self.kind == Kind::Object {
            let mut query = Select {
                key: Some(key),
                legacy_strings: self.legacy_strings,
                ..Select::default()
            };
            if reader::document(
                reader::SliceLexer::new(self.bytes),
                reader::MAX_DEPTH,
                &mut query,
            )
            .is_ok()
            {
                return self.subvalue(self.bytes, query.result);
            }
        }
        Self {
            legacy_strings: false,
            kind: Kind::Null,
            bytes: b"",
        }
    }
    pub fn elements(self) -> impl Iterator<Item = Self> {
        let mut rest = if self.kind == Kind::Array {
            &self.bytes[1..]
        } else {
            &[]
        };
        core::iter::from_fn(move || {
            let idx = rest
                .iter()
                .position(|b| !matches!(b, b',' | b' ' | b'\n' | b'\t' | b'\r'))?;
            rest = &rest[idx..];
            let mut query = Select {
                legacy_strings: self.legacy_strings,
                ..Select::default()
            };
            let used =
                reader::value(reader::SliceLexer::new(rest), reader::MAX_DEPTH, &mut query).ok()?;
            let item = self.subvalue(rest, query.result);
            rest = &rest[used..];
            Some(item)
        })
    }
    pub fn uint(self) -> Option<u64> {
        if self.kind != Kind::Number {
            return None;
        }
        if self.bytes == b"-0" {
            return Some(0);
        }
        let text = core::str::from_utf8(self.bytes).ok()?;
        text.parse().ok()
    }
    pub fn coerced_number(self) -> Option<xp_core::json::parse_number::Number> {
        use xp_core::json::parse_number::{parse, Number};
        match self.kind {
            Kind::Number => parse(self.bytes.iter().copied()),
            Kind::Bool(value) => Some(Number::Unsigned(value.into())),
            Kind::String => {
                let mut input = reader::SliceLexer::new(&self.bytes[1..]);
                let mut high = 0;
                let mut buf = [0; 4];
                // The document is validated. A non-ASCII code point cannot be a numeric digit.
                parse(
                    core::iter::from_fn(|| {
                        let n = reader::string_unit(
                            &mut input,
                            &mut high,
                            &mut buf,
                            self.string_policy(),
                        )
                        .ok()?;
                        if n == 0 || buf[0] == 0 {
                            None
                        } else {
                            Some(buf[0])
                        }
                    })
                    .fuse(),
                )
            }
            _ => None,
        }
    }
    pub fn text(self, mut emit: impl FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        if self.kind != Kind::String {
            return Err(Error::Syntax);
        }
        let mut input = reader::SliceLexer::new(&self.bytes[1..]);
        let mut buf = [0; 4];
        let mut high = 0;
        loop {
            let n = reader::string_unit(&mut input, &mut high, &mut buf, self.string_policy())?;
            if n == 0 {
                return Ok(());
            }
            emit(&buf[..n])?;
        }
    }
}
