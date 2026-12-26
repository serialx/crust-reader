#![forbid(unsafe_code)]
//! The shaping sequence and the script shapers (`OtShaper`, `OtNormalize`, `OtIndic`, `OtUse`).
//!
//! The sequence is HarfBuzz's hb_ot_shape_internal: character properties, vowel constraints,
//! normalization, character categories, GSUB stages with the shaper's work between them, then
//! positioning and hiding of default-ignorable characters.

pub mod indic;
pub mod normalize;
pub mod reorder;
pub mod syllables;
pub mod tables;
pub mod unicode;
pub mod use_shaper;

pub use unicode::language_tags_for;

use crate::{
    buffer::{gc, props, uprops, Buffer, GlyphInfo, GlyphPosition, RunContext, CONTEXT_MASK},
    digest::Digest,
    face::{Face, Scale},
    lookup,
    lookup_type::{Gpos, Gsub, LayoutTable},
    plan::{filters::LookupSettings, Pause, Plan, ShaperKind},
};
use unicode::set_unicode_props;

/// Most glyphs a run may become while shaping, relative to its length. Real text grows by a few
/// glyphs at most (split vowels, dotted circles); the cap stops pathological fonts and bounds
/// the buffer's reservation.
const MAX_LENGTH_FACTOR: usize = 2;
const MAX_LENGTH_EXTRA: usize = 16;
/// Nested-lookup budget (HarfBuzz's max_ops), relative to the run length.
const MAX_OPS_FACTOR: usize = 64;
const MAX_OPS_MIN: usize = 1024;

/// What the shaping sequence needs from the layout engine: `Engine`, or in the tests of
/// `test/shape_diff` the C++ one, to compare the sequence on its own.
pub trait Lookups {
    /// Applies one lookup across the buffer. GPOS needs a position for each glyph.
    fn apply_lookup(
        &self,
        face: &Face,
        scale: &Scale,
        buffer: &mut Buffer,
        table: LayoutTable,
        index: u16,
        settings: &LookupSettings,
    );

    /// Whether GSUB lookup `index` would substitute `glyphs`
    /// (hb_ot_layout_lookup_would_substitute). `digest`: the glyphs it can start at.
    fn would_substitute(
        &self,
        face: &Face,
        index: u16,
        digest: &Digest,
        glyphs: &[u32],
        zero_context: bool,
    ) -> bool;

    /// Joins mark and cursive attachment offsets once GPOS is done.
    fn propagate_attachment_offsets(&self, buffer: &mut Buffer);
}

/// Shapes one run of a single script (plus the joiners, dandas and dotted circle any Indic run
/// may contain) into glyph IDs in `buffer.info[].codepoint` and advances and offsets in scaled
/// units in `buffer.pos[]`. False when the run could not be shaped: the heap refused the
/// buffer's reservation (`buffer.successful` stays true), or the font's lookups failed the run
/// by growing it past its limit, nesting too deep or running too long.
///
/// `context` marks the first `before` and last `after` codepoints as context: they shape with
/// the rest, so a piece of a longer run sees its neighbours (word-start 'init', lookahead
/// rules, kerning), but their glyphs are dropped from the result.
#[must_use]
pub fn shape_with<L: Lookups + ?Sized>(
    lookups: &L,
    face: &Face,
    scale: &Scale,
    plan: &Plan,
    codepoints: &[u32],
    buffer: &mut Buffer,
    context: RunContext,
) -> bool {
    let count = codepoints.len();
    let max_glyphs = count
        .saturating_mul(MAX_LENGTH_FACTOR)
        .saturating_add(MAX_LENGTH_EXTRA);
    if !buffer.prepare(max_glyphs) {
        return false;
    }
    buffer.partial_context = context.partial;
    if count == 0 {
        return true;
    }
    // At most 64 * 32,760: `prepare` refuses longer runs.
    buffer.max_ops = (count * MAX_OPS_FACTOR).max(MAX_OPS_MIN) as i32;

    before_lookups(face, plan, codepoints, buffer, context);
    if !buffer.successful {
        return false;
    }
    apply_table(lookups, face, scale, plan, buffer, Gsub);
    if !buffer.successful {
        return false;
    }
    position(lookups, face, scale, plan, buffer);
    hide_default_ignorables(face, buffer);
    if context.before != 0 || context.after != 0 {
        // Every glyph keeps its source codepoint's mask: drop the context's.
        retain(buffer, |glyph| glyph.mask & CONTEXT_MASK == 0);
    }
    buffer.successful
}

/// The longest run `shape_with` can take without growing the buffer's reservation, so without
/// consulting the heap check.
pub fn max_run_length(buffer: &Buffer) -> usize {
    buffer.info.capacity().saturating_sub(MAX_LENGTH_EXTRA) / MAX_LENGTH_FACTOR
}

/// From characters to glyphs that are ready for the first lookup, unless the run fails.
pub fn before_lookups(
    face: &Face,
    plan: &Plan,
    codepoints: &[u32],
    buffer: &mut Buffer,
    context: RunContext,
) {
    set_characters(plan, codepoints, buffer, context);
    if plan.shaper != ShaperKind::Default {
        normalize::preprocess_vowel_constraints(plan.script, buffer);
    }
    normalize::normalize(face, plan, buffer);
    if !buffer.successful {
        return;
    }
    match plan.shaper {
        ShaperKind::Default => {}
        ShaperKind::Indic => indic::setup_masks(buffer),
        ShaperKind::Use => use_shaper::setup_masks(buffer),
    }
    map_glyphs(face, plan, buffer);
}

/// hb_set_unicode_props()
pub fn set_characters(plan: &Plan, codepoints: &[u32], buffer: &mut Buffer, context: RunContext) {
    let end = codepoints.len().saturating_sub(context.after);
    for (i, &codepoint) in codepoints.iter().enumerate() {
        let mut glyph = GlyphInfo {
            codepoint,
            mask: plan.global_mask,
            ..Default::default()
        };
        if i < context.before || i >= end {
            glyph.mask |= CONTEXT_MASK;
        }
        set_unicode_props(&mut glyph, &mut buffer.has_default_ignorables);
        if glyph.is_zwj() {
            glyph.unicode_props |= uprops::CONTINUATION;
        }
        buffer.info.push(glyph); // `prepare` reserved more than one per codepoint
    }
}

/// Maps characters to glyphs and sets their properties (hb_ot_layout_substitute_start).
pub fn map_glyphs(face: &Face, plan: &Plan, buffer: &mut Buffer) {
    for glyph in buffer.info.iter_mut() {
        glyph.codepoint = glyph.glyph_index.into();
        glyph.lig_props = 0;
        glyph.glyph_props = face.glyph_props(glyph.codepoint);
        if plan.fallback_glyph_classes {
            let is_mark = glyph.gen_cat() == gc::NON_SPACING_MARK && !glyph.is_default_ignorable();
            glyph.glyph_props = if is_mark {
                props::MARK
            } else {
                props::BASE_GLYPH
            };
        }
    }
    buffer.refresh_digest();
}

/// The shaper's work between two GSUB stages.
pub fn run_pause<L: Lookups + ?Sized>(
    pause: Pause,
    lookups: &L,
    face: &Face,
    plan: &Plan,
    buffer: &mut Buffer,
) {
    match pause {
        Pause::None => {}
        Pause::IndicSetupSyllables => indic::setup_syllables(buffer),
        Pause::IndicInitialReordering => indic::initial_reordering(lookups, face, plan, buffer),
        Pause::IndicFinalReordering => indic::final_reordering(lookups, face, plan, buffer),
        Pause::UseSetupSyllables => use_shaper::setup_syllables(plan, buffer),
        Pause::UseClearSubstitutionFlags => {
            for glyph in buffer.info.iter_mut() {
                glyph.glyph_props &= !props::SUBSTITUTED;
            }
        }
        Pause::UseRecordRphf => use_shaper::record_rphf(plan, buffer),
        Pause::UseRecordPref => use_shaper::record_pref(buffer),
        Pause::UseReorder => use_shaper::reorder(face, buffer),
    }
}

/// hb_ot_map_t::apply(): every stage's lookups, then its pause.
fn apply_table<L: Lookups + ?Sized>(
    lookups: &L,
    face: &Face,
    scale: &Scale,
    plan: &Plan,
    buffer: &mut Buffer,
    table: LayoutTable,
) {
    let mut first = 0;
    for stage in plan.stages[table].iter() {
        let last = usize::from(stage.last_lookup);
        for i in first..last {
            let settings = plan.settings(face, table, i);
            // Only lookups that can start at a glyph the buffer holds.
            let digest = settings.digest.as_ref();
            if digest.is_some_and(|digest| !digest.may_intersect(&buffer.digest)) {
                continue;
            }
            let index = plan.lookups[table].at(i).index;
            lookups.apply_lookup(face, scale, buffer, table, index, &settings);
            if !buffer.successful {
                return;
            }
        }
        first = first.max(last);
        if stage.pause == Pause::None {
            continue;
        }
        run_pause(stage.pause, lookups, face, plan, buffer);
        if !buffer.successful {
            return;
        }
        buffer.refresh_digest();
    }
}

fn zero_mark_widths(buffer: &mut Buffer, adjust_offsets: bool) {
    for (glyph, position) in buffer.info.iter().zip(buffer.pos.iter_mut()) {
        if !glyph.is_mark() {
            continue;
        }
        if adjust_offsets {
            position.x_offset = position.x_offset.wrapping_sub(position.x_advance);
            position.y_offset = position.y_offset.wrapping_sub(position.y_advance);
        }
        position.x_advance = 0;
        position.y_advance = 0;
    }
}

fn position<L: Lookups + ?Sized>(
    lookups: &L,
    face: &Face,
    scale: &Scale,
    plan: &Plan,
    buffer: &mut Buffer,
) {
    buffer.pos.clear();
    for glyph in buffer.info.iter() {
        // Reserved together with `info`.
        buffer.pos.push(GlyphPosition {
            x_advance: scale.em_scale_x(face.advance(glyph.codepoint)),
            ..Default::default()
        });
    }
    // USE zeroes mark advances before GPOS, the default shaper after it.
    let adjust_offsets = plan.adjust_mark_positioning_when_zeroing;
    if plan.zero_marks && plan.shaper == ShaperKind::Use {
        zero_mark_widths(buffer, adjust_offsets);
    }
    if plan.apply_gpos {
        apply_table(lookups, face, scale, plan, buffer, Gpos);
    }
    if plan.zero_marks && plan.shaper == ShaperKind::Default {
        zero_mark_widths(buffer, adjust_offsets);
    }
    if buffer.has_default_ignorables {
        for (glyph, position) in buffer.info.iter().zip(buffer.pos.iter_mut()) {
            if glyph.is_default_ignorable() {
                position.x_advance = 0;
                position.y_advance = 0;
                position.x_offset = 0;
            }
        }
    }
    lookups.propagate_attachment_offsets(buffer);
}

/// hb_ot_hide_default_ignorables(): joiners become an invisible space (or go, in a font without
/// one).
fn hide_default_ignorables(face: &Face, buffer: &mut Buffer) {
    if !buffer.has_default_ignorables {
        return;
    }
    let Some(space) = face.nominal_glyph(u32::from(b' ')) else {
        return retain(buffer, |glyph| !glyph.is_default_ignorable());
    };
    for glyph in buffer.info.iter_mut() {
        if glyph.is_default_ignorable() {
            glyph.codepoint = space;
        }
    }
}

/// Drops the glyphs, and their positions, that `keep` refuses.
fn retain(buffer: &mut Buffer, keep: fn(&GlyphInfo) -> bool) {
    let mut kept = 0;
    for i in 0..buffer.len() {
        let glyph = buffer.info.at(i);
        if keep(&glyph) {
            buffer.info.set(kept, glyph);
            buffer.pos.set(kept, buffer.pos.at(i));
            kept += 1;
        }
    }
    buffer.info.truncate(kept);
    buffer.pos.truncate(kept);
}

/// The layout engine of `crate::lookup`.
pub struct Engine;

impl Lookups for Engine {
    fn apply_lookup(
        &self,
        face: &Face,
        scale: &Scale,
        buffer: &mut Buffer,
        table: LayoutTable,
        index: u16,
        settings: &LookupSettings,
    ) {
        lookup::apply_lookup(face, scale, buffer, table, index, settings);
    }
    fn would_substitute(
        &self,
        face: &Face,
        index: u16,
        digest: &Digest,
        glyphs: &[u32],
        zero_context: bool,
    ) -> bool {
        lookup::would_substitute(face, index, digest, glyphs, zero_context)
    }
    fn propagate_attachment_offsets(&self, buffer: &mut Buffer) {
        lookup::propagate_attachment_offsets(buffer);
    }
}

/// `shape_with` over `crate::lookup`.
#[must_use]
pub fn shape(
    face: &Face,
    scale: &Scale,
    plan: &Plan,
    codepoints: &[u32],
    buffer: &mut Buffer,
    context: RunContext,
) -> bool {
    shape_with(&Engine, face, scale, plan, codepoints, buffer, context)
}
