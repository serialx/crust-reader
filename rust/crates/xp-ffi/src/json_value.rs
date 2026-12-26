#![forbid(unsafe_code)]
//! Operations on validated slice views. Object iteration preserves first-key order and last-value wins.
extern crate alloc;

use crate::json::Value;
use alloc::{borrow::Cow, vec::Vec};
use xp_core::json::{
    number,
    parse_number::{self, Number},
    reader::{self, Error, Kind},
};

enum KeyErrors {
    Propagate,
    // The native pair cursor treats an undecodable comparison as unequal.
    AssumeDifferent,
}

impl<'a> Value<'a> {
    pub fn decoded(self) -> Result<Cow<'a, [u8]>, Error> {
        if self.kind != Kind::String {
            return Err(Error::Syntax);
        }
        let raw = &self.bytes[1..self.bytes.len() - 1];
        if !raw.contains(&b'\\') {
            return Ok(Cow::Borrowed(raw));
        }
        let mut bytes = Vec::new();
        self.text(|p| {
            bytes.try_reserve(p.len()).map_err(|_| Error::Sink)?;
            bytes.extend_from_slice(p);
            Ok(())
        })?;
        Ok(Cow::Owned(bytes))
    }

    pub(super) fn take_value(self, input: &mut &'a [u8]) -> Option<Self> {
        let start = input
            .iter()
            .position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b',' | b':'))?;
        *input = &input[start..];
        let mut visitor = super::json::Select::for_borrowed_value(self.legacy_strings);
        let n = reader::value(
            reader::SliceLexer::new(input),
            reader::MAX_DEPTH,
            &mut visitor,
        )
        .ok()?;
        let v = self.subvalue(input, visitor.result);
        *input = &input[n..];
        Some(v)
    }
    fn read_pair(self, rest: &mut &'a [u8]) -> Option<(Self, Self)> {
        Some((self.take_value(rest)?, self.take_value(rest)?))
    }

    pub fn members(self) -> impl Iterator<Item = (Self, Self)> {
        let mut rest = if self.kind == Kind::Object {
            &self.bytes[1..]
        } else {
            &[]
        };
        core::iter::from_fn(move || self.read_pair(&mut rest))
    }

    pub(super) fn same_key(self, other: Self) -> Result<bool, Error> {
        if self.bytes == other.bytes {
            return Ok(true);
        }
        if self.legacy_strings || other.legacy_strings {
            // A raw UTF-8 byte sequence and the equivalent Unicode escape can compare equal.
            return Ok(self.decoded()? == other.decoded()?);
        }
        let (mut a, mut b) = (
            reader::SliceLexer::new(&self.bytes[1..]),
            reader::SliceLexer::new(&other.bytes[1..]),
        );
        let (mut ah, mut bh, mut ab, mut bb) = (0, 0, [0; 4], [0; 4]);
        loop {
            let n = reader::string_unit(&mut a, &mut ah, &mut ab, reader::StringPolicy::default())?;
            let m = reader::string_unit(&mut b, &mut bh, &mut bb, reader::StringPolicy::default())?;
            if ab[..n] != bb[..m] {
                return Ok(false);
            }
            if n == 0 {
                return Ok(true);
            }
        }
    }
    fn quoted(self, emit: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        emit(b"\"")?;
        self.text(|part| xp_core::json::write_content(part, &mut *emit))?;
        emit(b"\"")
    }

    // One walk for all visitors. Compare positions after reading a whole pair.
    // Keep the first key, the last value, and the cursor after the first pair.
    fn next_distinct(
        self,
        cursor: &mut usize,
        errors: KeyErrors,
    ) -> Result<Option<(Self, Self)>, Error> {
        if self.kind != Kind::Object {
            return Ok(None);
        }
        let Some(mut rest) = self.bytes.get((*cursor).max(1)..) else {
            return Ok(None);
        };
        'outer: while let Some((key, mut value)) = self.read_pair(&mut rest) {
            *cursor = self.bytes.len() - rest.len();
            let mut scan = &self.bytes[1..];
            while let Some((other, candidate)) = self.read_pair(&mut scan) {
                if scan.len() == rest.len() {
                    continue;
                }
                match key.same_key(other) {
                    Ok(false) => continue,
                    Err(e) => match errors {
                        KeyErrors::Propagate => return Err(e),
                        KeyErrors::AssumeDifferent => continue,
                    },
                    Ok(true) if scan.len() > rest.len() => continue 'outer,
                    Ok(true) => value = candidate,
                }
            }
            return Ok(Some((key, value)));
        }
        Ok(None)
    }

    pub(crate) fn next_legacy_pair(self, cursor: &mut usize) -> Option<(Self, Self)> {
        self.next_distinct(cursor, KeyErrors::AssumeDifferent)
            .ok()
            .flatten()
    }

    pub(crate) fn legacy_pairs(self) -> impl Iterator<Item = (Self, Self)> {
        let mut cursor = 0;
        core::iter::from_fn(move || self.next_legacy_pair(&mut cursor))
    }

    #[inline(never)]
    pub fn unique_members(
        self,
        mut each: impl FnMut(Self, Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut cursor = 0;
        while let Some((key, value)) = self.next_distinct(&mut cursor, KeyErrors::Propagate)? {
            each(key, value)?;
        }
        Ok(())
    }

    pub(crate) fn count_entries(self) -> usize {
        match self.kind {
            Kind::Object => {
                let mut count = 0;
                // The count API returns the prefix on a comparison error.
                let _ = self.unique_members(|_, _| {
                    count += 1;
                    Ok(())
                });
                count
            }
            Kind::Array => self.elements().count(),
            _ => 0,
        }
    }

    pub fn serialize(self, emit: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        match self.kind {
            Kind::Null => emit(b"null"),
            Kind::Bool(b) => emit(if b { b"true" } else { b"false" }),
            Kind::String => self.quoted(emit),
            Kind::Number => {
                let number =
                    parse_number::parse(self.bytes.iter().copied()).ok_or(Error::Syntax)?;
                let mut buf = [0; 32];
                let out = match number {
                    Number::Signed(n) => {
                        if n < 0 {
                            emit(b"-")?;
                        }
                        number::integer(n.unsigned_abs(), &mut buf)
                    }
                    Number::Unsigned(n) => number::integer(n, &mut buf),
                    Number::Float(n) => number::float(n, &mut buf),
                    Number::Double(n) => number::double(n, &mut buf),
                };
                emit(out)
            }
            Kind::Array => {
                emit(b"[")?;
                for (i, value) in self.elements().enumerate() {
                    if i != 0 {
                        emit(b",")?;
                    }
                    value.serialize(emit)?;
                }
                emit(b"]")
            }
            Kind::Object => {
                emit(b"{")?;
                let mut first = true;
                self.unique_members(|key, value| {
                    if !first {
                        emit(b",")?;
                    }
                    first = false;
                    key.quoted(emit)?;
                    emit(b":")?;
                    value.serialize(emit)
                })?;
                emit(b"}")
            }
            Kind::Key => Err(Error::Syntax),
        }
    }
}

impl<'a> Value<'a> {
    /// Stream the prefix used by a native C-string field into its final owner.
    pub fn cstring(self, mut emit: impl FnMut(&[u8])) -> Result<(), Error> {
        if self.kind != Kind::String {
            return Ok(());
        }
        let plain = &self.bytes[1..self.bytes.len() - 1];
        if !plain.contains(&b'\\') {
            emit(plain);
            return Ok(());
        }
        let mut buf = [0; 96];
        let mut at = 0;
        let mut terminated = false;
        self.text(|p| {
            if terminated {
                return Ok(());
            }
            if p == [0] {
                terminated = true;
                return Ok(());
            }
            if at + p.len() > buf.len() {
                emit(&buf[..at]);
                at = 0;
            }
            buf[at..at + p.len()].copy_from_slice(p);
            at += p.len();
            Ok(())
        })?;
        emit(&buf[..at]);
        Ok(())
    }
    pub fn string_or_empty(self) -> Result<Cow<'a, [u8]>, ()> {
        if self.kind == Kind::String {
            self.decoded().map_err(|_| ())
        } else {
            Ok(Cow::Borrowed(&[]))
        }
    }
    pub fn integer(self) -> Option<i64> {
        if self.kind != Kind::Number {
            return None;
        }
        if self.bytes == b"-0" {
            return Some(0);
        }
        core::str::from_utf8(self.bytes).ok()?.parse().ok()
    }
    pub fn bounded_json(self, out: &mut [u8]) -> Option<usize> {
        if self.kind == Kind::Null {
            return Some(0);
        }
        let mut at = 0;
        self.serialize(&mut |p| {
            out.get_mut(at..at + p.len())
                .ok_or(Error::Sink)?
                .copy_from_slice(p);
            at += p.len();
            Ok(())
        })
        .ok()?;
        Some(at)
    }
}

impl<'a> Value<'a> {
    pub fn converted_text(self) -> Result<Cow<'a, [u8]>, ()> {
        if self.kind == Kind::String {
            return self.string_or_empty();
        }
        let mut bytes = Vec::new();
        self.serialize(&mut |p| {
            bytes.try_reserve(p.len()).map_err(|_| Error::Sink)?;
            bytes.extend_from_slice(p);
            Ok(())
        })
        .map_err(|_| ())?;
        Ok(Cow::Owned(bytes))
    }
    pub fn coerced_i32(self) -> i32 {
        let float = |n: f64| {
            if (i32::MIN as f64..=i32::MAX as f64).contains(&n) {
                n as i32
            } else {
                0
            }
        };
        match self.coerced_number() {
            Some(Number::Signed(n)) => i32::try_from(n).unwrap_or(0),
            Some(Number::Unsigned(n)) => i32::try_from(n).unwrap_or(0),
            Some(Number::Float(n)) => float(n.into()),
            Some(Number::Double(n)) => float(n),
            None => 0,
        }
    }
}

// A 16-bit ArduinoJson slot ID reserves 0xffff as its null link.
const MAX_DOCUMENT_SLOTS: usize = u16::MAX as usize;

impl Value<'_> {
    pub(super) fn check_pool_limit(self) -> Result<(), Error> {
        // Every slot requires at least one input byte. Short documents need no count.
        if self.bytes.len() <= MAX_DOCUMENT_SLOTS || self.pool_end(0, false).is_ok() {
            return Ok(());
        }
        self.pool_end(0, true).map(|_| ())
    }

    // The first pass counts every spelling. Only a possible overflow needs
    // the slower lookup of space released when a duplicate replaces a value.
    fn pool_end(self, mut used: usize, duplicates: bool) -> Result<usize, Error> {
        if used > MAX_DOCUMENT_SLOTS {
            return Err(Error::Limit);
        }
        match self.kind {
            Kind::Array => {
                for value in self.elements() {
                    used = value.pool_end(used + 1, duplicates)?;
                }
            }
            Kind::Object => {
                let mut last = None;
                for (i, (key, value)) in self.members().enumerate() {
                    let mut old = None;
                    if duplicates {
                        if let Some((prev_key, prev_value)) = last {
                            if key.same_key(prev_key)? {
                                old = Some(prev_value);
                            }
                        }
                        if old.is_none() {
                            for (prev_key, prev_value) in self.members().take(i) {
                                if key.same_key(prev_key)? {
                                    old = Some(prev_value);
                                }
                            }
                        }
                    }
                    if let Some(previous) = old {
                        used -= previous.pool_end(0, true)?;
                    } else {
                        used += 2;
                    }
                    used = value.pool_end(used, duplicates)?;
                    last = Some((key, value));
                }
            }
            Kind::Number => {
                let extension = match self.coerced_number() {
                    Some(Number::Double(v)) => v != f64::from(v as f32),
                    Some(Number::Unsigned(v)) => v > u32::MAX as u64,
                    Some(Number::Signed(v)) => v < i32::MIN as i64,
                    _ => false,
                };
                used += usize::from(extension);
            }
            _ => {}
        }
        if used > MAX_DOCUMENT_SLOTS {
            Err(Error::Limit)
        } else {
            Ok(used)
        }
    }
}
