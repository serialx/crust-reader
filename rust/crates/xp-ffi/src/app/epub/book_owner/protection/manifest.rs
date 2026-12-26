#![forbid(unsafe_code)]
//! Preserve the SDK's loose tag and attribute matching, including tags split
//! across chunks. The package probe has already run before this scan.
extern crate alloc;
use super::{
    directory::Entry,
    platform::{hash, File},
    stream::Inflater,
    Error, CHUNK,
};
use crate::library::builder::sort_by;
use alloc::vec::Vec;
use xp_core::opds::contains;

#[derive(Default)]
pub(super) struct Manifest {
    pub encrypted: Vec<u64>,
    pub stored: Vec<u64>,
    pub sizes: Vec<(u64, u32)>,
    pub wide: bool,
}

fn space(b: &u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}
fn attr<'a>(tag: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    for (i, b) in tag.iter().enumerate() {
        if !space(b) {
            continue;
        }
        let Some(rest) = tag[i + 1..].strip_prefix(name) else {
            continue;
        };
        let mut rest = rest;
        while rest.first().is_some_and(space) {
            rest = &rest[1..]
        }
        let Some(mut rest) = rest.strip_prefix(b"=") else {
            continue;
        };
        while rest.first().is_some_and(space) {
            rest = &rest[1..]
        }
        let (&quote, value) = rest.split_first()?;
        if matches!(quote, b'"' | b'\'') {
            return Some(&value[..value.iter().position(|b| *b == quote)?]);
        }
    }
    None
}

// strtoul(..., 10) followed by the SDK's end-pointer and uint32_t checks.
fn original(bytes: &[u8]) -> Option<u32> {
    let mut s = bytes.split(|&b| b == 0).next()?;
    while s
        .first()
        .is_some_and(|b| b.is_ascii_whitespace() || *b == 11)
    {
        s = &s[1..]
    }
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'-' | b'+')) {
        s = &s[1..]
    }
    if s.is_empty() {
        return None;
    }
    let mut n = Some(0usize);
    for b in s {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n.and_then(|n| n.checked_mul(10)?.checked_add((b - b'0') as usize));
    }
    u32::try_from(match n {
        None => usize::MAX,
        Some(n) if negative => n.wrapping_neg(),
        Some(n) => n,
    })
    .ok()
}

#[derive(Default)]
struct Parser {
    wide: Option<bool>,
    last: Option<u64>,
}

fn reserve<T>(v: &mut Vec<T>, count: usize, err: Error) -> Result<(), Error> {
    // Match the SDK's 64-byte headroom test before each initial reservation.
    super::probe_heap(count * size_of::<T>() + 64).ok_or(err)?;
    v.try_reserve_exact(count).map_err(|_| err)
}

impl Parser {
    fn tag(&mut self, m: &mut Manifest, tag: &[u8]) -> Result<(), Error> {
        if tag.len() < 3 || matches!(tag[1], b'/' | b'?' | b'!') {
            return Ok(());
        }
        if contains(tag, b"EncryptionMethod") {
            self.wide = attr(tag, b"Algorithm").and_then(|a| {
                if contains(a, b"aes256-cbc") {
                    Some(true)
                } else if contains(a, b"aes128-cbc") {
                    Some(false)
                } else {
                    None
                }
            });
        } else if contains(tag, b"CipherReference") {
            if let (Some(wide), Some(uri)) = (
                self.wide.take(),
                attr(tag, b"URI").filter(|s| !s.is_empty()),
            ) {
                let h = hash(uri);
                self.last = Some(h);
                m.encrypted.try_reserve(1).map_err(|_| Error::Hashes)?;
                m.encrypted.push(h);
                m.wide |= wide;
            }
        } else if let Some(h) = self.last.filter(|_| contains(tag, b"Compression")) {
            if attr(tag, b"Method") == Some(b"0") {
                m.stored.try_reserve(1).map_err(|_| Error::Stored)?;
                m.stored.push(h);
            }
            if let Some(n) = attr(tag, b"OriginalLength").and_then(original) {
                m.sizes.try_reserve(1).map_err(|_| Error::Sizes)?;
                m.sizes.push((h, n));
            }
        }
        Ok(())
    }

    fn feed(&mut self, m: &mut Manifest, carry: &mut Vec<u8>, data: &[u8]) -> Result<(), Error> {
        // Retain at most 4096 bytes, append at most CHUNK within the reservation.
        carry.extend_from_slice(data);
        let mut rest = carry.as_slice();
        while let Some(start) = rest.iter().position(|b| *b == b'<') {
            rest = &rest[start..];
            let Some(end) = rest.iter().position(|b| *b == b'>') else {
                let n = rest.len();
                if n > 4096 {
                    return Err(Error::Manifest);
                }
                let from = carry.len() - n;
                carry.copy_within(from.., 0);
                carry.truncate(n);
                return Ok(());
            };
            self.tag(m, &rest[..=end])?;
            rest = &rest[end + 1..];
        }
        carry.clear();
        Ok(())
    }
}

impl Manifest {
    pub fn scan(&mut self, file: &File, entry: &Entry) -> Result<(), Error> {
        let mut at = entry.offset(file).ok_or(Error::Offset)?;
        let mut inflater = match entry.method {
            0 => None,
            8 => Some(Inflater::new().ok_or(Error::ManifestInflate)?),
            _ => return Err(Error::Method),
        };
        let mut buf = super::buffer(CHUNK * 2).ok_or(Error::Scratch)?;
        let (input, output) = buf.split_at_mut(CHUNK);
        let mut carry = Vec::new();
        reserve(&mut carry, 4096 + CHUNK + 1, Error::Carry)?;
        // Attributes borrow carry. Preserve the old refusal threshold without
        // holding a second copy of each URI.
        super::probe_heap(1025 + 64).ok_or(Error::Attribute)?;
        reserve(&mut self.encrypted, 256, Error::Hashes)?;
        reserve(&mut self.sizes, 256, Error::Sizes)?;
        reserve(&mut self.stored, 64, Error::Stored)?;
        let mut parser = Parser::default();
        let mut left = entry.compressed as usize;
        let mut ended = false;
        while left > 0 && !ended {
            let n = left.min(CHUNK);
            file.read(at, &mut input[..n]).ok_or(Error::Manifest)?;
            at += n as u64;
            left -= n;
            let feed = |data: &[u8]| parser.feed(self, &mut carry, data);
            if let Some(inflate) = &mut inflater {
                ended = inflate.feed(&input[..n], output, feed, Error::Manifest)?;
            } else {
                parser.feed(self, &mut carry, &input[..n])?;
            }
        }
        if inflater.is_some() && !ended {
            return Err(Error::Manifest);
        }
        sort_by(&mut self.encrypted, Ord::cmp);
        sort_by(&mut self.stored, Ord::cmp);
        sort_by(&mut self.sizes, Ord::cmp);
        Ok(())
    }
}
