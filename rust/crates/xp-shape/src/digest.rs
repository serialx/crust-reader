#![forbid(unsafe_code)]
//! HarfBuzz's set digest: a three-mask Bloom filter over glyph IDs. Whether a lookup "would
//! substitute" depends on it for some subtable formats, so it is reproduced exactly. It also
//! lets lookup application skip glyphs and lookups that cannot match.

/// Digests as stored in memory and in the CPac table: the three masks as little-endian
/// 64-bit words.
pub const DIGEST_BYTES: usize = 24;

const SHIFTS: [u32; 3] = [4, 0, 6]; // hb_set_digest_shifts

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Digest {
    pub masks: [u64; 3],
}

const fn bit(glyph: u32, shift: u32) -> u64 {
    1 << ((glyph >> shift) & 63)
}

impl Digest {
    pub const ANY: Self = Self { masks: [!0; 3] };

    pub fn add(&mut self, glyph: u32) {
        for (mask, shift) in self.masks.iter_mut().zip(SHIFTS) {
            *mask |= bit(glyph, shift);
        }
    }

    pub fn add_range(&mut self, a: u32, b: u32) {
        for (mask, shift) in self.masks.iter_mut().zip(SHIFTS) {
            if (b >> shift).wrapping_sub(a >> shift) >= 63 {
                *mask = !0;
            } else {
                let (first, last) = (bit(a, shift), bit(b, shift));
                *mask |= last
                    .wrapping_add(last.wrapping_sub(first))
                    .wrapping_sub(u64::from(last < first));
            }
        }
    }

    pub fn may_have(&self, glyph: u32) -> bool {
        self.masks
            .iter()
            .zip(SHIFTS)
            .all(|(mask, shift)| mask & bit(glyph, shift) != 0)
    }

    pub fn may_intersect(&self, other: &Digest) -> bool {
        self.masks.iter().zip(&other.masks).all(|(a, b)| a & b != 0)
    }

    pub fn to_bytes(&self) -> [u8; DIGEST_BYTES] {
        let mut out = [0; DIGEST_BYTES];
        for (bytes, mask) in out.as_chunks_mut::<8>().0.iter_mut().zip(self.masks) {
            *bytes = mask.to_le_bytes();
        }
        out
    }
}

/// Record `index` of a list of stored digests.
fn record(records: &[u8], index: usize) -> Option<&[u8; DIGEST_BYTES]> {
    records.as_chunks().0.get(index)
}

/// Digest `index` of a list of stored digests; one that rules out no glyph past its end.
pub fn read_digest(records: &[u8], index: usize) -> Digest {
    let mut digest = Digest::ANY;
    if let Some(record) = record(records, index) {
        for (mask, bytes) in digest.masks.iter_mut().zip(record.as_chunks::<8>().0) {
            *mask = u64::from_le_bytes(*bytes);
        }
    }
    digest
}

/// Whether stored digest `index` may hold `glyph`, reading only as many masks as it takes to
/// rule the glyph out.
pub fn record_may_have(records: &[u8], index: usize, glyph: u32) -> bool {
    record(records, index).is_none_or(|record| {
        record
            .as_chunks::<8>()
            .0
            .iter()
            .zip(SHIFTS)
            .all(|(bytes, shift)| {
                // One byte of the mask holds the bit.
                let at = (glyph >> shift) & 63;
                bytes
                    .get(at as usize / 8)
                    .is_none_or(|byte| byte >> (at % 8) & 1 != 0)
            })
    })
}
