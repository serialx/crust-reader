#![forbid(unsafe_code)]
//! Fallible output for a flat HTTP response object.
use super::alloc::vec::Vec;
use xp_core::json::{number, write_string};

pub(super) struct Object {
    inline: [u8; 128],
    used: usize,
    bytes: Vec<u8>,
}
impl Default for Object {
    fn default() -> Self {
        Self {
            inline: [0; 128],
            used: 0,
            bytes: Vec::new(),
        }
    }
}
impl Object {
    fn append(&mut self, bytes: &[u8]) -> Result<(), ()> {
        if self.bytes.is_empty() {
            let end = self.used.checked_add(bytes.len()).ok_or(())?;
            if end <= self.inline.len() {
                self.inline[self.used..end].copy_from_slice(bytes);
                self.used = end;
                return Ok(());
            }
            self.bytes.try_reserve(end).map_err(|_| ())?;
            self.bytes.extend_from_slice(&self.inline[..self.used]);
        }
        self.bytes.try_reserve(bytes.len()).map_err(|_| ())?;
        self.bytes.extend_from_slice(bytes);
        self.used = self.bytes.len();
        Ok(())
    }
    fn key(&mut self, key: &[u8]) -> Result<(), ()> {
        self.append(if self.used == 0 { b"{" } else { b"," })?;
        write_string(key, |p| self.append(p))?;
        self.append(b":")
    }
    pub(super) fn text(&mut self, key: &[u8], value: &[u8]) -> Result<(), ()> {
        self.key(key)?;
        write_string(value, |p| self.append(p))
    }
    pub(super) fn parts(&mut self, key: &[u8], parts: &[&[u8]]) -> Result<(), ()> {
        self.key(key)?;
        self.append(b"\"")?;
        for part in parts {
            xp_core::json::write_content(part, &mut |bytes| self.append(bytes))?;
        }
        self.append(b"\"")
    }
    pub(super) fn boolean(&mut self, key: &[u8], value: bool) -> Result<(), ()> {
        self.key(key)?;
        self.append(if value { b"true" } else { b"false" })
    }
    pub(super) fn integer(&mut self, key: &[u8], value: i64) -> Result<(), ()> {
        self.key(key)?;
        if value < 0 {
            self.append(b"-")?;
        }
        self.append(number::integer(value.unsigned_abs(), &mut [0; 32]))
    }
    pub(super) fn finish(&mut self) -> Result<&[u8], ()> {
        self.append(if self.used == 0 { b"{}" } else { b"}" })?;
        Ok(if self.bytes.is_empty() {
            &self.inline[..self.used]
        } else {
            &self.bytes
        })
    }
}
