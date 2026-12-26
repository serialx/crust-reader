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

// The binary divisors are exact. At a half, the C locale rounds to even.
pub(super) fn size(bytes: u32, out: &mut [u8; 16]) -> &[u8] {
    let (n, suffix): (_, &[u8]) = if bytes >= 1 << 20 {
        let n = round(bytes, 20, 10);
        let digits = decimal(&mut [0; 10], n / 10).len();
        out[digits] = b'.';
        out[digits + 1] = b'0' + (n % 10) as u8;
        out[digits + 2..digits + 5].copy_from_slice(b" MB");
        out[..digits].copy_from_slice(decimal(&mut [0; 10], n / 10));
        return &out[..digits + 5];
    } else if bytes >= 1024 {
        (round(bytes, 10, 1), b" KB")
    } else {
        (bytes, b" B")
    };
    let mut buf = [0; 10];
    let d = decimal(&mut buf, n);
    out[..d.len()].copy_from_slice(d);
    out[d.len()..d.len() + suffix.len()].copy_from_slice(suffix);
    &out[..d.len() + suffix.len()]
}
fn round(n: u32, bits: u32, factor: u32) -> u32 {
    let unit = 1 << bits;
    let fraction = (n & (unit - 1)) * factor;
    let q = (n >> bits) * factor + (fraction >> bits);
    q + u32::from((fraction & (unit - 1)) + (q & 1) > unit / 2)
}
