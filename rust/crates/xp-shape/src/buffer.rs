//! The glyph string being shaped.

use crate::{digest::Digest, heap::heap_available, list::List};
use core::mem::size_of;

/// Unicode properties per glyph (HarfBuzz's unicode_props): general category in the low five
/// bits, flags above, and for marks the combining class (for ZWJ/ZWNJ the joiner flags) in
/// the high byte.
pub mod uprops {
    pub const GEN_CAT: u16 = 0x001F;
    pub const IGNORABLE: u16 = 0x0020;
    pub const HIDDEN: u16 = 0x0040;
    pub const CONTINUATION: u16 = 0x0080;
    pub const CF_ZWJ: u16 = 0x0100;
    pub const CF_ZWNJ: u16 = 0x0200;
}

/// The hb_unicode_general_category_t values used here.
pub mod gc {
    pub const FORMAT: u8 = 1;
    pub const UNASSIGNED: u8 = 2;
    pub const OTHER_LETTER: u8 = 7;
    pub const SPACING_MARK: u8 = 10;
    pub const NON_SPACING_MARK: u8 = 12;
    pub const fn is_mark(category: u8) -> bool {
        category >= SPACING_MARK && category <= NON_SPACING_MARK
    }
}

/// Glyph properties, as HarfBuzz keeps them: the GDEF class in the low bits (matching the
/// LookupFlag ignore bits), the mark attachment class in the high byte, and what
/// substitution did to the glyph.
pub mod props {
    pub const BASE_GLYPH: u16 = 0x02;
    pub const LIGATURE: u16 = 0x04;
    pub const MARK: u16 = 0x08;
    pub const SUBSTITUTED: u16 = 0x10;
    pub const LIGATED: u16 = 0x20;
    pub const MULTIPLIED: u16 = 0x40;
    pub const PRESERVE: u16 = SUBSTITUTED | LIGATED | MULTIPLIED;
}

/// Mask bit of context codepoints (see `RunContext`), below the feature bits.
pub const CONTEXT_MASK: u32 = 1 << 0;

/// Codepoints around a piece of a longer run, shaped but not output.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RunContext {
    pub before: usize,
    pub after: usize,
    /// The context may start or end inside a syllable: no dotted circle for a context
    /// syllable that looks broken only because it was cut.
    pub partial: bool,
}

/// The same memory layout as `ot::GlyphInfo`.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct GlyphInfo {
    /// Unicode until glyphs are mapped, then the glyph ID.
    pub codepoint: u32,
    /// Feature bits that apply to this glyph.
    pub mask: u32,
    /// The normalizer's glyph for `codepoint`.
    pub glyph_index: u16,
    pub glyph_props: u16,
    pub unicode_props: u16,
    /// lig_id:3 | IS_LIG_BASE | component:4
    pub lig_props: u8,
    /// serial:4 | syllable type:4
    pub syllable: u8,
    /// The shaper's character category.
    pub category: u8,
    /// The Indic shaper's visual position.
    pub position: u8,
}

const IS_LIG_BASE: u8 = 0x10;

impl GlyphInfo {
    pub fn gen_cat(&self) -> u8 {
        (self.unicode_props & uprops::GEN_CAT) as u8
    }
    pub fn is_unicode_mark(&self) -> bool {
        gc::is_mark(self.gen_cat())
    }
    pub fn combining_class(&self) -> u8 {
        if self.is_unicode_mark() {
            (self.unicode_props >> 8) as u8
        } else {
            0
        }
    }
    pub fn is_default_ignorable(&self) -> bool {
        self.unicode_props & uprops::IGNORABLE != 0 && !self.substituted()
    }
    pub fn is_zwnj(&self) -> bool {
        self.gen_cat() == gc::FORMAT && self.unicode_props & uprops::CF_ZWNJ != 0
    }
    pub fn is_zwj(&self) -> bool {
        self.gen_cat() == gc::FORMAT && self.unicode_props & uprops::CF_ZWJ != 0
    }
    pub fn is_hidden(&self) -> bool {
        self.unicode_props & uprops::HIDDEN != 0
    }

    pub fn syllable_type(&self) -> u8 {
        self.syllable & 0x0F
    }
    pub fn pack_syllable(serial: u32, kind: u8) -> u8 {
        (serial << 4) as u8 | kind
    }

    pub fn is_base_glyph(&self) -> bool {
        self.glyph_props & props::BASE_GLYPH != 0
    }
    pub fn is_ligature(&self) -> bool {
        self.glyph_props & props::LIGATURE != 0
    }
    pub fn is_mark(&self) -> bool {
        self.glyph_props & props::MARK != 0
    }
    pub fn substituted(&self) -> bool {
        self.glyph_props & props::SUBSTITUTED != 0
    }
    pub fn ligated(&self) -> bool {
        self.glyph_props & props::LIGATED != 0
    }
    pub fn multiplied(&self) -> bool {
        self.glyph_props & props::MULTIPLIED != 0
    }
    pub fn ligated_and_didnt_multiply(&self) -> bool {
        self.ligated() && !self.multiplied()
    }

    pub fn lig_id(&self) -> u8 {
        self.lig_props >> 5
    }
    pub fn ligated_internal(&self) -> bool {
        self.lig_props & IS_LIG_BASE != 0
    }
    pub fn lig_comp(&self) -> u32 {
        if self.ligated_internal() {
            0
        } else {
            u32::from(self.lig_props & 0x0F)
        }
    }
    pub fn lig_num_comps(&self) -> u32 {
        if self.is_ligature() && self.ligated_internal() {
            u32::from(self.lig_props & 0x0F)
        } else {
            1
        }
    }
    /// Components this glyph contributes when ligated again: the later pieces of a
    /// MultipleSubst belong to the first piece's component.
    pub fn lig_num_comps_in_ligation(&self) -> u32 {
        if self.multiplied() && self.lig_comp() != 0 {
            0
        } else {
            self.lig_num_comps()
        }
    }
    pub fn set_lig_props_for_ligature(&mut self, id: u8, comps: u32) {
        self.lig_props = id << 5 | IS_LIG_BASE | (comps & 0x0F) as u8;
    }
    pub fn set_lig_props_for_mark(&mut self, id: u8, comp: u32) {
        self.lig_props = id << 5 | (comp & 0x0F) as u8;
    }
}

/// The same memory layout as `ot::GlyphPosition`.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct GlyphPosition {
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    /// Relative index of the glyph this one attaches to.
    pub attach_chain: i16,
    /// `ATTACH_TYPE_*`
    pub attach_type: u8,
}

pub const ATTACH_TYPE_MARK: u8 = 1;
pub const ATTACH_TYPE_CURSIVE: u8 = 2;

/// Lookups nested inside context lookups. HarfBuzz allows 64 levels; real fonts nest two or
/// three deep. A deeper font fails the run, so the limit is part of the result and must be
/// the one of the C++ shaper (`OT_MAX_NESTING_LEVEL`): two on a board without PSRAM.
pub const MAX_NESTING_LEVEL: usize = if cfg!(feature = "two-level-nesting") {
    2
} else {
    8
};
/// Glyphs one context rule may match (HB_MAX_CONTEXT_LENGTH).
pub const MAX_CONTEXT_LENGTH: usize = 64;

/// A matched context rule whose nested lookups still have to run. They run one after the
/// other from this list, so stack use does not grow with the nesting depth of a font.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct NestedRule {
    /// Offset in GSUB or GPOS of the rule's records: sequence position and lookup index,
    /// two bytes each. Every subtable view ends where its table ends, so a read through the
    /// whole table gives the same as one through the rule's own view.
    pub records: u32,
    /// Lookup properties to go back to after a nested lookup.
    pub saved_props: u32,
    /// Where the match ends, as nested lookups grow or shrink the glyph string.
    pub end: i32,
    /// Glyphs in the buffer before the nested lookup that is running.
    pub original_length: u32,
    /// Matched glyphs: the used part of this level's row of `match_stack`.
    pub count: u16,
    pub lookup_count: u16,
    /// The next record to run.
    pub next: u16,
    /// Sequence position of the record that is running.
    pub idx: u16,
}

/// The glyph string being shaped. Unlike HarfBuzz there is no separate output buffer:
/// substitutions edit the one array in place, so "before idx" is the output HarfBuzz would
/// have produced so far.
///
/// A buffer is meant to be reused: `prepare` reserves all lists once for the run's maximum
/// length, and nothing grows while a run is shaped. Operations that would exceed the
/// reservation fail the run instead.
#[derive(Debug)]
pub struct Buffer {
    pub info: List<GlyphInfo>,
    pub pos: List<GlyphPosition>,
    /// Scratch for passes that rebuild the glyph string (normalization, vowel constraints,
    /// dotted circles); swapped with `info`.
    pub scratch: List<GlyphInfo>,
    /// Scratch for the USE syllable machine: indices of the glyphs it reads.
    pub indices: List<u16>,
    pub idx: usize,
    /// Most glyphs a run may grow to while shaping.
    pub max_length: usize,
    /// Nested-lookup budget, as HarfBuzz's max_ops: stops fonts whose lookups recurse
    /// without end.
    pub max_ops: i32,
    pub successful: bool,
    /// The run failed at a lookup below `MAX_NESTING_LEVEL`.
    pub nested_too_deep: bool,
    /// Allocates ligature IDs (HarfBuzz's next_serial).
    pub serial: u8,
    /// The 'rand' feature's generator.
    pub random_state: u32,
    /// See `RunContext::partial`.
    pub partial_context: bool,
    pub has_default_ignorables: bool,
    pub has_broken_syllable: bool,
    pub has_gpos_attachment: bool,
    /// Every glyph ID the buffer holds or has held since the last refresh, so lookups that
    /// cannot start at any of them are skipped outright.
    pub digest: Digest,
    /// Match positions per nesting level (row 0: the top-level lookup).
    pub match_stack: [[u16; MAX_CONTEXT_LENGTH]; MAX_NESTING_LEVEL + 1],
    /// The rule each nesting level is running.
    pub nested: [NestedRule; MAX_NESTING_LEVEL + 1],
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Buffer {
    /// For tests: this returns some 1.6 KB by value. The service makes its buffer with `init`.
    pub const fn new() -> Self {
        const RULE: NestedRule = NestedRule {
            records: 0,
            saved_props: 0,
            end: 0,
            original_length: 0,
            count: 0,
            lookup_count: 0,
            next: 0,
            idx: 0,
        };
        Self {
            info: List::new(),
            pos: List::new(),
            scratch: List::new(),
            indices: List::new(),
            idx: 0,
            max_length: 0,
            max_ops: 0,
            successful: true,
            nested_too_deep: false,
            serial: 0,
            random_state: 1,
            partial_context: false,
            has_default_ignorables: false,
            has_broken_syllable: false,
            has_gpos_attachment: false,
            digest: Digest { masks: [0; 3] },
            match_stack: [[0; MAX_CONTEXT_LENGTH]; MAX_NESTING_LEVEL + 1],
            nested: [RULE; MAX_NESTING_LEVEL + 1],
        }
    }

    /// Makes zeroed memory the buffer that `new` returns.
    ///
    /// # Safety
    /// `place` is aligned and holds zeros.
    pub unsafe fn init(place: *mut Self) {
        (&raw mut (*place).info).write(List::new());
        (&raw mut (*place).pos).write(List::new());
        (&raw mut (*place).scratch).write(List::new());
        (&raw mut (*place).indices).write(List::new());
        (&raw mut (*place).successful).write(true);
        (&raw mut (*place).random_state).write(1);
    }

    pub fn len(&self) -> usize {
        self.info.len()
    }

    pub fn is_empty(&self) -> bool {
        self.info.is_empty()
    }

    /// The glyph at `idx`, or a zeroed one past the end.
    pub fn cur(&self) -> GlyphInfo {
        self.info.at(self.idx)
    }

    /// Clears the run state and reserves room for `max_glyphs`; false when the reservation
    /// could not be made.
    #[must_use]
    pub fn prepare(&mut self, max_glyphs: usize) -> bool {
        self.info.clear();
        self.pos.clear();
        self.scratch.clear();
        self.idx = 0;
        self.max_length = max_glyphs;
        self.successful = true;
        self.nested_too_deep = false;
        self.serial = 0;
        self.random_state = 1;
        self.partial_context = false;
        self.has_default_ignorables = false;
        self.has_broken_syllable = false;
        self.has_gpos_attachment = false;
        self.digest = Digest::default();
        if max_glyphs > usize::from(u16::MAX) + 1 {
            return false; // `indices` holds glyph positions as u16
        }
        if self.info.capacity() >= max_glyphs {
            return true;
        }
        let bytes = max_glyphs
            * (2 * size_of::<GlyphInfo>() + size_of::<GlyphPosition>() + size_of::<u16>());
        if !heap_available(bytes) {
            return false;
        }
        self.indices.clear();
        if self.info.reserve(max_glyphs)
            && self.scratch.reserve(max_glyphs)
            && self.pos.reserve(max_glyphs)
            && self.indices.reserve(max_glyphs)
        {
            return true;
        }
        // The capacity of `info` stands for all four lists: give back what was reserved.
        self.info = List::new();
        self.scratch = List::new();
        self.pos = List::new();
        self.indices = List::new();
        false
    }

    pub fn allocate_lig_id(&mut self) -> u8 {
        loop {
            self.serial = self.serial.checked_add(1).unwrap_or(1);
            let id = self.serial & 0x07;
            if id != 0 {
                return id;
            }
        }
    }

    /// Whether `extra` more glyphs fit the reservation; marks the run failed when they do not.
    pub fn can_grow(&mut self, extra: usize) -> bool {
        if self.len().saturating_add(extra) <= self.max_length {
            return true;
        }
        self.successful = false;
        false
    }

    /// Deletes `info[i]` (a ligature component, an empty MultipleSubst).
    pub fn remove_glyph(&mut self, i: usize) {
        self.info.remove(i);
    }

    /// Moves `info[from]` to position `to`, shifting what lies between.
    pub fn move_glyph(&mut self, from: usize, to: usize) {
        self.info.relocate(from, to);
    }

    pub fn reverse_range(&mut self, start: usize, end: usize) {
        if let Some(range) = self.info.get_mut(start..end) {
            range.reverse();
        }
    }

    pub fn refresh_digest(&mut self) {
        self.digest = Digest::default();
        for glyph in self.info.iter() {
            self.digest.add(glyph.codepoint);
        }
    }
}
