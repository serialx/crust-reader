#![forbid(unsafe_code)]
//! Bounds-checked big-endian views over OpenType table bytes.
//!
//! Fonts come from users, so every read is checked: a read past the end yields zero and an
//! offset past the end yields an empty view, which the layout code treats like an absent
//! (null) subtable. Nothing is copied.

use core::cmp::Ordering;

pub const fn tag(t: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*t)
}

/// A view from some offset to the end of a table. Offsets are `u32` and wrap, as in C++.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Table<'a> {
    data: &'a [u8],
}

impl<'a> Table<'a> {
    pub const EMPTY: Self = Self { data: &[] };

    pub fn new(data: &'a [u8]) -> Self {
        // Lengths are 32-bit. Only a host could pass more.
        Self {
            data: data.get(..u32::MAX as usize).unwrap_or(data),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn len(&self) -> u32 {
        self.data.len() as u32
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Whether `count` bytes at `offset` lie inside the table.
    pub fn has(&self, offset: u32, count: u32) -> bool {
        offset <= self.len() && count <= self.len() - offset
    }

    #[inline(always)]
    fn read<const N: usize>(&self, offset: u32) -> [u8; N] {
        match self
            .data
            .get(offset as usize..)
            .and_then(<[u8]>::first_chunk)
        {
            Some(bytes) => *bytes,
            None => [0; N],
        }
    }

    pub fn u8(&self, offset: u32) -> u8 {
        let [byte] = self.read(offset);
        byte
    }

    pub fn u16(&self, offset: u32) -> u16 {
        u16::from_be_bytes(self.read(offset))
    }

    pub fn s16(&self, offset: u32) -> i16 {
        self.u16(offset) as i16
    }

    pub fn u24(&self, offset: u32) -> u32 {
        let [a, b, c] = self.read(offset);
        u32::from_be_bytes([0, a, b, c])
    }

    pub fn u32(&self, offset: u32) -> u32 {
        u32::from_be_bytes(self.read(offset))
    }

    /// The u16 count stored at `field`, clamped to the `record_size`-byte records that fit
    /// from offset `first` on.
    #[inline(always)]
    pub fn count16(&self, field: u32, first: u32, record_size: u32) -> u16 {
        let fits = self
            .len()
            .checked_sub(first)
            .and_then(|bytes| bytes.checked_div(record_size))
            .unwrap_or(0);
        u32::from(self.u16(field)).min(fits) as u16
    }

    /// The subtable `offset` bytes in; empty for a null (zero) or out-of-range offset.
    pub fn at(&self, offset: u32) -> Table<'a> {
        match self.data.get(offset as usize..) {
            Some(data) if offset != 0 => Table { data },
            _ => Table::EMPTY,
        }
    }

    /// The subtable whose 16-bit offset is stored at `field`.
    pub fn offset16(&self, field: u32) -> Table<'a> {
        self.at(u32::from(self.u16(field)))
    }

    /// The subtable whose 32-bit offset is stored at `field`.
    pub fn offset32(&self, field: u32) -> Table<'a> {
        self.at(self.u32(field))
    }

    /// The `N`-byte records after a 4-byte header, as many as the header declares and fit.
    #[inline(always)]
    fn records<const N: usize>(&self) -> &'a [[u8; N]] {
        let all = match self.data.get(4..) {
            Some(bytes) => bytes.as_chunks::<N>().0,
            None => &[],
        };
        all.get(..usize::from(self.u16(2))).unwrap_or(all)
    }
}

/// The binary search every OpenType table here uses, over `0..count`. `order` compares the
/// wanted key with the record at an index. The probes are the same as in C++, which matters
/// for tables that are not sorted. A count of 2^31 or more finds nothing.
#[inline(always)]
pub(crate) fn search(count: u32, mut order: impl FnMut(u32) -> Ordering) -> Option<u32> {
    let mut lo = 0i32;
    let mut hi = (count as i32).saturating_sub(1);
    while lo <= hi {
        let mid = (lo as u32).wrapping_add(hi as u32) / 2;
        match order(mid) {
            Ordering::Less => hi = (mid as i32).wrapping_sub(1),
            Ordering::Greater => lo = (mid as i32).wrapping_add(1),
            Ordering::Equal => return Some(mid),
        }
    }
    None
}

fn pair(a: u8, b: u8) -> u32 {
    u32::from(u16::from_be_bytes([a, b]))
}

/// The value `(start, value)` of the range record that holds `glyph`.
#[inline(always)]
fn find_range(ranges: &[[u8; 6]], glyph: u32) -> Option<(u32, u32)> {
    let mut found = (0, 0);
    search(ranges.len() as u32, |mid| {
        let Some(&[s0, s1, e0, e1, v0, v1]) = ranges.get(mid as usize) else {
            return Ordering::Less;
        };
        let start = pair(s0, s1);
        if glyph < start {
            Ordering::Less
        } else if glyph > pair(e0, e1) {
            Ordering::Greater
        } else {
            found = (start, pair(v0, v1));
            Ordering::Equal
        }
    })?;
    Some(found)
}

/// Coverage index of `glyph`.
pub fn coverage_index(coverage: Table, glyph: u32) -> Option<u32> {
    match coverage.u16(0) {
        1 => {
            let glyphs = coverage.records::<2>();
            search(glyphs.len() as u32, |mid| match glyphs.get(mid as usize) {
                Some(&[a, b]) => glyph.cmp(&pair(a, b)),
                None => Ordering::Less,
            })
        }
        2 => {
            let (start, first) = find_range(coverage.records(), glyph)?;
            Some(first + (glyph - start))
        }
        _ => None,
    }
}

/// Class of `glyph` in a ClassDef table; 0 for glyphs it does not list.
pub fn class_of(class_def: Table, glyph: u32) -> u16 {
    match class_def.u16(0) {
        1 => {
            let start = u32::from(class_def.u16(2));
            let count = u32::from(class_def.u16(4));
            match glyph.checked_sub(start) {
                Some(index) if index < count => class_def.u16(6 + 2 * index),
                _ => 0,
            }
        }
        2 => find_range(class_def.records(), glyph).map_or(0, |(_, class)| class as u16),
        _ => 0,
    }
}
