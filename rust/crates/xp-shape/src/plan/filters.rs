#![forbid(unsafe_code)]
//! Lookup filters: which glyphs each lookup and each of its subtables can start at.

use super::PlannedLookup;
use crate::{
    digest::{read_digest, Digest, DIGEST_BYTES},
    face::{subtable, subtable_count, Face, FilterRecords},
    heap::heap_available,
    list::List,
    lookup_type::{gpos, gsub, resolve_extension, Gpos, Gsub, LayoutTable},
    table::Table,
};
use core::mem::size_of;

/// Largest value a feature can carry (HB_OT_MAP_MAX_VALUE); the 'rand' feature uses it to ask
/// for a random alternate.
pub const MAX_FEATURE_VALUE: u8 = 255;

/// Per-lookup settings from the feature map.
#[derive(Clone, Copy, Debug)]
pub struct LookupSettings<'a> {
    /// Glyphs the lookup can start at; lets application skip the others without reading the
    /// lookup's subtables. `None`: any glyph.
    pub digest: Option<Digest>,
    /// Per subtable, the glyphs it can start at (`digest::record_may_have`). `None`: subtables
    /// are not filtered.
    pub subtable_digests: Option<&'a [u8]>,
    pub mask: u32,
    pub auto_zwnj: bool,
    pub auto_zwj: bool,
    pub random: bool,
    pub per_syllable: bool,
}

/// The coverage table a subtable starts matching with (get_coverage()).
fn subtable_coverage<'a>(table: LayoutTable, kind: u16, subtable: Table<'a>) -> Table<'a> {
    let (kind, st) = resolve_extension(table, kind, subtable);
    match (table, kind) {
        (Gsub, gsub::CONTEXT) | (Gpos, gpos::CONTEXT) if st.u16(0) == 3 => st.offset16(6),
        // The first input coverage, after the backtrack.
        (Gsub, gsub::CHAIN) | (Gpos, gpos::CHAIN) if st.u16(0) == 3 => {
            st.offset16(4 + 2 * u32::from(st.u16(2)) + 2)
        }
        _ => st.offset16(2),
    }
}

fn collect_coverage(coverage: Table, digest: &mut Digest) {
    match coverage.u16(0) {
        1 => {
            for i in 0..u32::from(coverage.count16(2, 4, 2)) {
                digest.add(u32::from(coverage.u16(4 + 2 * i)));
            }
        }
        2 => {
            for i in 0..u32::from(coverage.count16(2, 4, 6)) {
                digest.add_range(
                    u32::from(coverage.u16(4 + 6 * i)),
                    u32::from(coverage.u16(6 + 6 * i)),
                );
            }
        }
        _ => {}
    }
}

/// Union of the coverage of every subtable of a lookup: the glyphs it can start at.
pub fn lookup_digest(face: &Face, table: LayoutTable, lookup_index: u16) -> Digest {
    let mut digest = Digest::default();
    let lookup = face.lookup(table, u32::from(lookup_index));
    for i in 0..subtable_count(lookup) {
        let coverage = subtable_coverage(table, lookup.u16(0), subtable(lookup, i));
        collect_coverage(coverage, &mut digest);
    }
    digest
}

/// Appends the same digest for each subtable of the lookup, as records. False when the list
/// has no room for them.
pub fn append_subtable_digests(
    face: &Face,
    table: LayoutTable,
    lookup_index: u16,
    out: &mut List<u8>,
) -> bool {
    let lookup = face.lookup(table, u32::from(lookup_index));
    (0..subtable_count(lookup)).all(|i| {
        let mut digest = Digest::default();
        let coverage = subtable_coverage(table, lookup.u16(0), subtable(lookup, i));
        collect_coverage(coverage, &mut digest);
        out.extend(&digest.to_bytes())
    })
}

/// The filters of one table's planned lookups, for a font without a CPac table.
#[derive(Debug)]
pub(super) struct Filters {
    /// Per planned lookup its digest.
    lookup_digests: List<u8>,
    /// Per planned lookup the index of its first subtable digest.
    subtable_starts: List<u32>,
    subtable_digests: List<u8>,
}

impl Filters {
    pub const fn new() -> Self {
        Self {
            lookup_digests: List::new(),
            subtable_starts: List::new(),
            subtable_digests: List::new(),
        }
    }

    fn clear(&mut self) {
        self.lookup_digests.clear();
        self.subtable_starts.clear();
        self.subtable_digests.clear();
    }

    pub fn memory_bytes(&self) -> usize {
        self.lookup_digests.capacity()
            + self.subtable_starts.capacity() * size_of::<u32>()
            + self.subtable_digests.capacity()
    }

    /// Computes the filters, unless the font has them. Without the memory for them, lookups
    /// run unfiltered.
    pub fn build(&mut self, face: &Face, table: LayoutTable, lookups: &[PlannedLookup]) {
        self.clear();
        if face.filters(table).is_none() && !self.compute(face, table, lookups) {
            self.clear();
        }
    }

    fn compute(&mut self, face: &Face, table: LayoutTable, lookups: &[PlannedLookup]) -> bool {
        // 64-bit: planned lookups may share one lookup of 65535 subtables.
        let subtables: u64 = lookups
            .iter()
            .map(|lookup| u64::from(subtable_count(face.lookup(table, u32::from(lookup.index)))))
            .sum();
        let count = lookups.len();
        let bytes = (count as u64 + subtables) * DIGEST_BYTES as u64
            + count as u64 * size_of::<u32>() as u64;
        if bytes > u64::from(u32::MAX) || !heap_available(bytes as usize) {
            return false;
        }
        self.lookup_digests.reserve(count * DIGEST_BYTES)
            && self.subtable_starts.reserve(count)
            && self
                .subtable_digests
                .reserve(subtables as usize * DIGEST_BYTES)
            && lookups.iter().all(|lookup| {
                let start = self.subtable_digests.len() / DIGEST_BYTES;
                self.lookup_digests
                    .extend(&lookup_digest(face, table, lookup.index).to_bytes())
                    && self.subtable_starts.push(start as u32)
                    && append_subtable_digests(
                        face,
                        table,
                        lookup.index,
                        &mut self.subtable_digests,
                    )
            })
    }

    /// The digest and the subtable digests of planned lookup `i`, which is lookup `index` of
    /// the font. `None`: not filtered.
    pub fn of<'a>(
        &'a self,
        font: Option<&'a FilterRecords>,
        i: usize,
        index: u16,
    ) -> Option<(Digest, &'a [u8])> {
        let (digest, start, subtables) = match font {
            Some(records) => (
                read_digest(records.lookup_digests, usize::from(index)),
                records.first_subtable(u32::from(index)),
                records.subtable_digests,
            ),
            None if self.lookup_digests.is_empty() => return None,
            None => (
                read_digest(&self.lookup_digests, i),
                self.subtable_starts.at(i),
                &*self.subtable_digests,
            ),
        };
        let subtables = (start as usize)
            .checked_mul(DIGEST_BYTES)
            .and_then(|at| subtables.get(at..));
        Some((digest, subtables.unwrap_or_default()))
    }
}
