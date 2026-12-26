//! Byte strings for event templates. Keep short names and decimal fields
//! inline like the native strings, with a trailing zero for SDK calls.
#![forbid(unsafe_code)]
use super::*;
#[derive(Debug)]
pub(super) enum Bytes {
    Short([u8; 16]),
    Long(Vec<u8>),
}
impl Default for Bytes {
    fn default() -> Self {
        Self::Short([0; 16])
    }
}
impl core::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Short(b) => c_prefix(b),
            Self::Long(v) => &v[..v.len() - 1],
        }
    }
}
impl Bytes {
    pub(super) fn terminated(&self) -> &CStr {
        let raw = match self {
            Self::Short(b) => b.as_slice(),
            Self::Long(v) => v.as_slice(),
        };
        CStr::from_bytes_until_nul(raw).unwrap_or(c"")
    }
    pub fn ptr(&self) -> *const c_char {
        match self {
            Self::Short(b) => b.as_ptr().cast(),
            Self::Long(v) => v.as_ptr().cast(),
        }
    }
    pub fn join(parts: &[&[u8]]) -> Result<Self, Error> {
        let mut result = Self::default();
        for part in parts {
            result.push(part)?;
        }
        Ok(result)
    }
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let pos = self.len();
        self.replace(pos, 0, bytes)
    }
    fn replace(&mut self, pos: usize, n: usize, bytes: &[u8]) -> Result<(), Error> {
        // Callers pass the location of a matched window, or the end.
        let old = self.len();
        let size = (old - n).checked_add(bytes.len()).ok_or(Error::Sink)?;
        if let Self::Short(b) = self {
            if size < 16 && !bytes.contains(&0) {
                b.copy_within(pos + n..=old, pos + bytes.len());
                b[pos..pos + bytes.len()].copy_from_slice(bytes);
                return Ok(());
            }
            let mut v = Vec::new();
            v.try_reserve_exact(size.max(old).checked_add(1).ok_or(Error::Sink)?)
                .map_err(|_| Error::Sink)?;
            v.extend_from_slice(&b[..=old]);
            *self = Self::Long(v);
        }
        if let Self::Long(v) = self {
            if size > old {
                v.try_reserve(size - old).map_err(|_| Error::Sink)?;
                v.resize(size + 1, 0);
            }
            v.copy_within(pos + n..=old, pos + bytes.len());
            v.truncate(size + 1);
            v[pos..pos + bytes.len()].copy_from_slice(bytes);
        }
        Ok(())
    }
    pub fn substitute(&mut self, key: &[u8], value: &[u8]) -> Result<(), Error> {
        if key.is_empty() {
            return Ok(());
        }
        let mut pos = 0;
        while let Some(i) = self[pos..].windows(key.len()).position(|w| w == key) {
            pos += i;
            self.replace(pos, key.len(), value)?;
            pos += value.len();
        }
        Ok(())
    }
    pub fn number(n: i64) -> Result<Self, Error> {
        let mut digits = [0; 20];
        let mut at = digits.len();
        let mut value = n.unsigned_abs();
        loop {
            at -= 1;
            digits[at] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        if n < 0 {
            at -= 1;
            digits[at] = b'-';
        }
        Self::join(&[&digits[at..]])
    }
    pub fn variant(v: Value) -> Result<Self, Error> {
        if let Some(n) = v.integer() {
            return Self::number(n);
        }
        Self::text(v)
    }
    pub fn text(v: Value) -> Result<Self, Error> {
        let mut out = Self::default();
        let mut result = Ok(());
        v.cstring(|s| {
            if result.is_ok() {
                result = out.push(s)
            }
        })?;
        result?;
        Ok(out)
    }
    pub fn field(v: Value, default: &[u8]) -> Result<Self, Error> {
        Self::join(&[c_prefix(&text_or(v, default)?)])
    }
}
