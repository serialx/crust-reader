//! One font's shaping tables, read in place (nothing is copied).

use crate::{
    buffer::props,
    digest::DIGEST_BYTES,
    lookup_type::{extension_type, lookup_flag, LayoutTable, PerTable, LAYOUT_TABLES},
    table::{class_of, coverage_index, search, tag, Table},
};
use core::cmp::Ordering;

/// The tables shaping reads. head and cmap are required; the others may be empty (a font
/// without hmtx advances every glyph by half an em, as in HarfBuzz). CPac and CPpl hold the
/// lookup filters and shaping plans the .cpfont converter precomputes (docs/file-formats.md);
/// other fonts have none.
#[derive(Clone, Copy, Default, Debug)]
pub struct FaceTables<'a> {
    pub head: Table<'a>,
    pub hhea: Table<'a>,
    pub maxp: Table<'a>,
    pub hmtx: Table<'a>,
    pub cmap: Table<'a>,
    pub gdef: Table<'a>,
    pub gsub: Table<'a>,
    pub gpos: Table<'a>,
    pub cpac: Table<'a>,
    pub cppl: Table<'a>,
}

impl<'a> FaceTables<'a> {
    /// Table views into a whole sfnt (a TrueType/OpenType file or the .cpfont layout font)
    /// held in memory. `None` when the table directory is unreadable.
    pub fn from_sfnt(data: &'a [u8]) -> Option<Self> {
        let sfnt = Table::new(data);
        if sfnt.len() < 12 {
            return None;
        }
        let mut out = Self::default();
        for i in 0..u32::from(sfnt.u16(4)) {
            let record = 12 + 16 * i;
            if !sfnt.has(record, 16) {
                return None;
            }
            let offset = sfnt.u32(record + 8);
            let size = sfnt.u32(record + 12);
            if !sfnt.has(offset, size) {
                continue;
            }
            const HEAD: u32 = tag(b"head");
            const HHEA: u32 = tag(b"hhea");
            const MAXP: u32 = tag(b"maxp");
            const HMTX: u32 = tag(b"hmtx");
            const CMAP: u32 = tag(b"cmap");
            const GDEF: u32 = tag(b"GDEF");
            const GSUB: u32 = tag(b"GSUB");
            const GPOS: u32 = tag(b"GPOS");
            const CPAC: u32 = tag(b"CPac");
            const CPPL: u32 = tag(b"CPpl");
            let table = match sfnt.u32(record) {
                HEAD => &mut out.head,
                HHEA => &mut out.hhea,
                MAXP => &mut out.maxp,
                HMTX => &mut out.hmtx,
                CMAP => &mut out.cmap,
                GDEF => &mut out.gdef,
                GSUB => &mut out.gsub,
                GPOS => &mut out.gpos,
                CPAC => &mut out.cpac,
                CPPL => &mut out.cppl,
                _ => continue,
            };
            // `at` treats offset 0 as absent; here it is the start of the file.
            let bytes = data.get(offset as usize..).unwrap_or_default();
            *table = Table::new(bytes.get(..size as usize).unwrap_or_default());
        }
        Some(out)
    }
}

/// Font-unit to output-unit scaling, as hb_font_t does it: `scale` units per em (26.6 fixed
/// point in the firmware) and the pixel size hinting device tables are looked up at.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
pub struct Scale {
    pub x_scale: i32,
    pub y_scale: i32,
    pub x_mult: i64,
    pub y_mult: i64,
    pub x_multf: f32,
    pub y_multf: f32,
    pub x_ppem: u32,
    pub y_ppem: u32,
}

impl Scale {
    pub fn new(scale: i32, ppem: u32, upem: u16) -> Self {
        let mult = (i64::from(scale) * 0x10000)
            .checked_div(i64::from(upem))
            .unwrap_or(0);
        let multf = scale as f32 / f32::from(upem);
        Self {
            x_scale: scale,
            y_scale: scale,
            x_mult: mult,
            y_mult: mult,
            x_multf: multf,
            y_multf: multf,
            x_ppem: ppem,
            y_ppem: ppem,
        }
    }

    pub fn em_scale_x(&self, v: i32) -> i32 {
        em_scale(v, self.x_mult)
    }
    pub fn em_scale_y(&self, v: i32) -> i32 {
        em_scale(v, self.y_mult)
    }
    pub fn em_fscale_x(&self, v: i32) -> f32 {
        v as f32 * self.x_multf
    }
    pub fn em_fscale_y(&self, v: i32) -> f32 {
        v as f32 * self.y_multf
    }
}

fn em_scale(v: i32, mult: i64) -> i32 {
    (i64::from(v).wrapping_mul(mult).wrapping_add(32768) >> 16) as i32
}

/// One table's lookup filters in a CPac table (docs/file-formats.md).
#[derive(Clone, Copy, Default, Debug)]
pub struct FilterRecords<'a> {
    /// One digest per lookup.
    pub lookup_digests: &'a [u8],
    /// Per lookup, the index of its first subtable record (u32).
    pub subtable_starts: Table<'a>,
    /// One digest per subtable.
    pub subtable_digests: &'a [u8],
}

impl FilterRecords<'_> {
    pub fn first_subtable(&self, lookup_index: u32) -> u32 {
        self.subtable_starts.u32(4 * lookup_index)
    }
}

#[derive(Debug)]
pub struct Face<'a> {
    cmap_subtable: Table<'a>,
    cmap_format: u16,
    hmtx: Table<'a>,
    long_metrics: u16,
    bearing_count: u32,
    upem: u16,
    glyph_count: u32,

    glyph_class_def: Table<'a>,
    mark_attach_class_def: Table<'a>,
    mark_glyph_sets: Table<'a>,
    mark_glyph_set_count: u16,

    layout: PerTable<Table<'a>>,
    filters: Option<PerTable<FilterRecords<'a>>>,
    compiled_plans: Table<'a>,
}

/// The cmap subtable for (platform, encoding), found by binary search as the encoding
/// records are sorted.
fn find_cmap_subtable<'a>(cmap: Table<'a>, platform: u32, encoding: u32) -> Table<'a> {
    let key = platform << 16 | encoding;
    let record = |mid| 4 + 8 * mid;
    match search(u32::from(cmap.u16(2)), |mid| {
        key.cmp(&cmap.u32(record(mid)))
    }) {
        Some(mid) => cmap.offset32(record(mid) + 4),
        None => Table::EMPTY,
    }
}

fn format4_glyph(t: Table, cp: u32) -> Option<u32> {
    if cp > 0xFFFF {
        return None;
    }
    let seg_count = u32::from(t.u16(6)) / 2;
    let end_codes = 14;
    let start_codes = end_codes + 2 * seg_count + 2;
    let id_deltas = start_codes + 2 * seg_count;
    let id_range_offsets = id_deltas + 2 * seg_count;
    let glyph_ids = id_range_offsets + 2 * seg_count;
    let mut start = 0;
    let mid = search(seg_count, |mid| {
        if cp > u32::from(t.u16(end_codes + 2 * mid)) {
            return Ordering::Greater;
        }
        start = u32::from(t.u16(start_codes + 2 * mid));
        if cp < start {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    })?;
    let range_offset = u32::from(t.u16(id_range_offsets + 2 * mid));
    let delta = u32::from(t.u16(id_deltas + 2 * mid));
    let glyph = if range_offset == 0 {
        cp + delta
    } else {
        let index = (range_offset / 2 + (cp - start) + mid).wrapping_sub(seg_count);
        let glyph_id_count = u32::from(t.u16(2)).saturating_sub(glyph_ids) / 2;
        if index >= glyph_id_count {
            return None;
        }
        match t.u16(glyph_ids + 2 * index) {
            0 => return None,
            glyph => u32::from(glyph) + delta,
        }
    };
    Some(glyph & 0xFFFF).filter(|&glyph| glyph != 0)
}

fn format12_glyph(t: Table, cp: u32, constant: bool) -> Option<u32> {
    // A damaged count can take the offset past 32 bits, where it wraps.
    let group = |mid: u32| mid.wrapping_mul(12).wrapping_add(16);
    let mut start = 0;
    let mid = search(t.u32(12), |mid| {
        start = t.u32(group(mid));
        if cp < start {
            Ordering::Less
        } else if cp > t.u32(group(mid).wrapping_add(4)) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    })?;
    let first = t.u32(group(mid).wrapping_add(8));
    let glyph = if constant {
        first
    } else {
        first.wrapping_add(cp - start)
    };
    Some(glyph).filter(|&glyph| glyph != 0)
}

impl<'a> Face<'a> {
    /// `None` when a required table is missing.
    pub fn new(tables: &FaceTables<'a>) -> Option<Self> {
        if tables.head.is_empty() || tables.cmap.is_empty() {
            return None;
        }
        // Same subtable preference as HarfBuzz: full-repertoire Unicode first.
        const PREFERENCE: [(u8, u8); 8] = [
            (3, 10),
            (0, 6),
            (0, 4),
            (3, 1),
            (0, 3),
            (0, 2),
            (0, 1),
            (0, 0),
        ];
        let cmap_subtable = PREFERENCE
            .iter()
            .map(|&(platform, encoding)| {
                find_cmap_subtable(tables.cmap, u32::from(platform), u32::from(encoding))
            })
            .find(|subtable| !subtable.is_empty())
            .unwrap_or_default();

        let glyph_count = u32::from(tables.maxp.u16(4));
        let hmtx = tables.hmtx;
        // At most 65535 either way, so the cast keeps the value.
        let long_metrics = u32::from(tables.hhea.u16(34)).min(hmtx.len() / 4);
        let bearing_capacity = long_metrics + (hmtx.len() - 4 * long_metrics) / 2;

        let gdef = tables.gdef;
        let mut mark_glyph_sets = Table::EMPTY;
        let mut mark_glyph_set_count = 0;
        if gdef.u32(0) >= 0x0001_0002 {
            mark_glyph_sets = gdef.offset16(12);
            if mark_glyph_sets.u16(0) == 1 {
                mark_glyph_set_count = mark_glyph_sets.u16(2);
            }
        }

        let version1 = |table: Table<'a>| {
            if table.u16(0) == 1 {
                table
            } else {
                Table::EMPTY
            }
        };
        let mut face = Self {
            cmap_subtable,
            cmap_format: cmap_subtable.u16(0),
            hmtx,
            long_metrics: long_metrics as u16,
            bearing_count: glyph_count.min(bearing_capacity),
            upem: match tables.head.u16(18) {
                upem @ 16..=16384 => upem,
                _ => 1000,
            },
            glyph_count,
            glyph_class_def: gdef.offset16(4),
            mark_attach_class_def: gdef.offset16(10),
            mark_glyph_sets,
            mark_glyph_set_count,
            layout: PerTable {
                gsub: version1(tables.gsub),
                gpos: version1(tables.gpos),
            },
            filters: None,
            compiled_plans: tables.cppl,
        };
        face.filters = face.read_filters(tables.cpac);
        Some(face)
    }

    /// CPac (docs/file-formats.md): u16 version (1), u16 reserved, u16 lookup count per table
    /// (GSUB, GPOS), u32 subtable count per table, then per table the lookup digests, the u32
    /// first-subtable index per lookup and the subtable digests. Used only when every count
    /// and index matches the font's own lookups, so no stored value can point outside the
    /// table.
    fn read_filters(&self, cpac: Table<'a>) -> Option<PerTable<FilterRecords<'a>>> {
        if cpac.u16(0) != 1 {
            return None;
        }
        let mut rest = cpac.data().get(16..)?;
        let mut take = |count: u32, size: usize| {
            let (part, tail) = rest.split_at_checked((count as usize).checked_mul(size)?)?;
            rest = tail;
            Some(part)
        };
        let mut found = PerTable::default();
        for (i, table) in (0u32..).zip(LAYOUT_TABLES) {
            let lookups = u32::from(cpac.u16(4 + 2 * i));
            let subtables = cpac.u32(8 + 4 * i);
            if lookups != u32::from(self.lookup_count(table)) {
                return None;
            }
            let records = FilterRecords {
                lookup_digests: take(lookups, DIGEST_BYTES)?,
                subtable_starts: Table::new(take(lookups, 4)?),
                subtable_digests: take(subtables, DIGEST_BYTES)?,
            };
            let mut total = 0u32;
            for lookup in 0..lookups {
                if records.first_subtable(lookup) != total {
                    return None;
                }
                total = total.wrapping_add(u32::from(subtable_count(self.lookup(table, lookup))));
            }
            if total != subtables {
                return None;
            }
            found[table] = records;
        }
        Some(found)
    }

    pub fn upem(&self) -> u16 {
        self.upem
    }

    pub fn glyph_count(&self) -> u32 {
        self.glyph_count
    }

    /// cmap lookup; `None` when the font does not map `cp`.
    pub fn nominal_glyph(&self, cp: u32) -> Option<u32> {
        let t = self.cmap_subtable;
        let mapped = |glyph: u32| Some(glyph).filter(|&glyph| glyph != 0);
        match self.cmap_format {
            0 if cp <= 0xFF => mapped(u32::from(t.u8(6 + cp))),
            4 => format4_glyph(t, cp),
            6 => {
                let index = cp.checked_sub(u32::from(t.u16(6)))?;
                if index >= u32::from(t.u16(8)) {
                    return None;
                }
                mapped(u32::from(t.u16(10 + 2 * index)))
            }
            12 => format12_glyph(t, cp, false),
            13 => format12_glyph(t, cp, true),
            _ => None,
        }
    }

    /// hmtx advance in font units.
    pub fn advance(&self, glyph: u32) -> i32 {
        let Some(last) = self.long_metrics.checked_sub(1) else {
            return i32::from(self.upem / 2);
        };
        if glyph < self.bearing_count {
            return i32::from(self.hmtx.u16(4 * glyph.min(u32::from(last))));
        }
        0
    }

    pub fn has_glyph_classes(&self) -> bool {
        !self.glyph_class_def.is_empty()
    }

    pub fn glyph_props(&self, glyph: u32) -> u16 {
        match class_of(self.glyph_class_def, glyph) {
            1 => props::BASE_GLYPH,
            2 => props::LIGATURE,
            3 => props::MARK | class_of(self.mark_attach_class_def, glyph) << 8,
            _ => 0,
        }
    }

    pub fn mark_set_covers(&self, set: u32, glyph: u32) -> bool {
        set < u32::from(self.mark_glyph_set_count)
            && coverage_index(self.mark_glyph_sets.offset32(4 + 4 * set), glyph).is_some()
    }

    /// Drops UseMarkFilteringSet when the set does not exist, as HarfBuzz does.
    pub fn sanitize_lookup_props(&self, lookup_props: u32) -> u32 {
        if lookup_props >> 16 >= u32::from(self.mark_glyph_set_count) {
            return lookup_props & !lookup_flag::USE_MARK_FILTERING_SET;
        }
        lookup_props
    }

    pub fn layout(&self, table: LayoutTable) -> Table<'a> {
        self.layout[table]
    }

    pub fn lookup_count(&self, table: LayoutTable) -> u16 {
        self.layout(table).offset16(8).u16(0)
    }

    /// Lookup `index`; empty when the table has none, or a damaged one.
    pub fn lookup(&self, table: LayoutTable, index: u32) -> Table<'a> {
        let list = self.layout(table).offset16(8);
        if index >= u32::from(list.u16(0)) {
            return Table::EMPTY;
        }
        let lookup = list.offset16(2 + 2 * index);
        // Every subtable of an Extension lookup must extend the same type, or HarfBuzz's
        // Lookup::sanitize drops the lookup: a reverse chaining subtable applied in a forward
        // pass (or the reverse) would never move past its glyph.
        if lookup.u16(0) == extension_type(table) {
            let extended_type = |i: u32| {
                let st = lookup.offset16(6 + 2 * i);
                if st.u16(0) == 1 {
                    st.u16(2)
                } else {
                    0
                }
            };
            let first = extended_type(0);
            if (1..u32::from(subtable_count(lookup))).any(|i| extended_type(i) != first) {
                return Table::EMPTY;
            }
        }
        lookup
    }

    /// Precomputed lookup filters of a table; `None` when the font has none or they do not
    /// match its lookups.
    pub fn filters(&self, table: LayoutTable) -> Option<&FilterRecords<'a>> {
        self.filters.as_ref().map(|filters| &filters[table])
    }

    /// Precompiled shaping plans (the CPpl table); empty when the font has none.
    pub fn compiled_plans(&self) -> Table<'a> {
        self.compiled_plans
    }
}

/// Subtables of a lookup whose offsets lie inside the table: its declared count unless the
/// font is malformed.
pub fn subtable_count(lookup: Table) -> u16 {
    lookup.count16(4, 6, 2)
}

/// Subtable `i` of a lookup, not yet resolved if it is an Extension.
pub fn subtable<'a>(lookup: Table<'a>, i: u16) -> Table<'a> {
    lookup.offset16(6 + 2 * u32::from(i))
}

/// LookupFlag, plus the mark filtering set in the high 16 bits when used.
pub fn lookup_props(lookup: Table) -> u32 {
    let flag = u32::from(lookup.u16(2));
    if flag & lookup_flag::USE_MARK_FILTERING_SET == 0 {
        return flag;
    }
    let set = lookup.u16(6 + 2 * u32::from(lookup.u16(4)));
    flag | u32::from(set) << 16
}
