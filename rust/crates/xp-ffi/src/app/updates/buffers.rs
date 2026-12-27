#![forbid(unsafe_code)]
use super::bank::{Bank, Heap};
use core::ffi::{c_char, CStr};

// Match the short-string boundary and growth of the canvas strings.
// The host trace uses libc++ on macOS. The firmware uses libstdc++.
const INLINE: usize = if cfg!(target_os = "macos") { 22 } else { 15 };
pub(super) enum Label {
    Short([u8; INLINE + 1]),
    Long(Bank<u8>),
}
impl Default for Label {
    fn default() -> Self {
        Self::Short([0; INLINE + 1])
    }
}
impl Label {
    fn data(&self) -> &[u8] {
        match self {
            Self::Short(b) => b,
            Self::Long(b) => b,
        }
    }
    pub fn ptr(&self) -> *const c_char {
        self.data().as_ptr().cast()
    }
    pub fn empty(&self) -> bool {
        self.data()[0] == 0
    }
    pub fn append(&mut self, other: &Self) {
        let len = |s: &Self| s.data().iter().position(|b| *b == 0).unwrap_or(0);
        self.write(len(self), &other.data()[..len(other)], false);
    }
    pub fn assign(&mut self, a: &CStr, b: &CStr) {
        self.write(0, a.to_bytes(), false);
        self.write(a.to_bytes().len(), b.to_bytes(), false);
    }
    fn write(&mut self, at: usize, value: &[u8], initial: bool) {
        let end = at + value.len();
        let old = self.data();
        if end >= old.len() {
            let mut cap = end;
            if !initial {
                cap = cap.max((old.len() - 1) * 2);
            }
            if cfg!(target_os = "macos") {
                cap |= 15;
            }
            let mut buf = Bank::with_capacity_in(cap + 1, Heap);
            buf.resize(cap + 1, 0);
            buf[..at].copy_from_slice(&old[..at]);
            *self = Self::Long(buf);
        }
        let bytes: &mut [u8] = match self {
            Self::Short(b) => b,
            Self::Long(b) => b,
        };
        bytes[at..end].copy_from_slice(value);
        bytes[end] = 0;
    }
    pub fn join(parts: &[&[u8]]) -> Self {
        let mut result = Self::default();
        let mut at = 0;
        for (i, part) in parts.iter().enumerate() {
            result.write(at, part, i == 0);
            at += part.len();
        }
        result
    }
}

pub(super) fn decimal(buf: &mut [u8; 10], mut n: u32) -> &[u8] {
    let mut i = 10;
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            return &buf[i..];
        }
    }
}
