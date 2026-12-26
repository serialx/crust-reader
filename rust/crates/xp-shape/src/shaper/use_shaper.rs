#![forbid(unsafe_code)]
//! The Universal Shaping Engine, as far as the Indic blocks need it: Sinhala always shapes with
//! it, and so do fonts that tag an Indic script with the "3" script tags (dev3, bng3, ...). A
//! port of HarfBuzz's hb-ot-shaper-use.cc.

use super::{
    syllables::{for_each_syllable, glyphs, insert_dotted_circles, Circle, Serial, USE},
    unicode::char_data,
};
use crate::{
    buffer::{Buffer, GlyphInfo},
    categories::{ucat, usyl},
    face::Face,
    plan::Plan,
};

fn is_halant(glyph: &GlyphInfo) -> bool {
    matches!(glyph.category, ucat::H | ucat::HVM | ucat::IS) && !glyph.ligated()
}

fn is_post_base(glyph: &GlyphInfo) -> bool {
    is_halant(glyph)
        || matches!(
            glyph.category,
            ucat::FAbv
                | ucat::FBlw
                | ucat::FPst
                | ucat::FMAbv
                | ucat::FMBlw
                | ucat::FMPst
                | ucat::MAbv
                | ucat::MBlw
                | ucat::MPst
                | ucat::MPre
                | ucat::VAbv
                | ucat::VBlw
                | ucat::VPst
                | ucat::VPre
                | ucat::VMAbv
                | ucat::VMBlw
                | ucat::VMPst
                | ucat::VMPre
        )
}

pub fn setup_masks(buffer: &mut Buffer) {
    for glyph in buffer.info.iter_mut() {
        glyph.category = char_data(glyph.codepoint).use_category;
    }
}

pub fn setup_syllables(plan: &Plan, buffer: &mut Buffer) {
    find_syllables(buffer);
    // setup_rphf_mask(): the first glyphs of each syllable may form repha.
    if plan.use_rphf_mask != 0 {
        for_each_syllable(buffer, |buffer, start, end| {
            let is_repha = buffer.info.at(start).category == ucat::R;
            let limit = if is_repha { 1 } else { 3.min(end - start) };
            for glyph in glyphs(buffer, start, start + limit) {
                glyph.mask |= plan.use_rphf_mask;
            }
        });
    }
    setup_topographical_masks(&plan.use_topographical_masks, buffer);
}

fn find_syllables(buffer: &mut Buffer) {
    // The machine skips CGJ-category characters (ZWJ among them), and a ZWNJ that a mark
    // follows.
    let Buffer { info, indices, .. } = buffer;
    indices.clear();
    let mut rest = &info[..];
    let mut i = 0;
    while let Some((glyph, after)) = rest.split_first() {
        let skipped = match glyph.category {
            ucat::CGJ => true,
            ucat::ZWNJ => after
                .iter()
                .find(|next| next.category != ucat::CGJ)
                .is_some_and(GlyphInfo::is_unicode_mark),
            _ => false,
        };
        if !skipped {
            indices.push(i); // `prepare` reserved one per glyph
        }
        rest = after;
        i = i.wrapping_add(1);
    }
    for glyph in info.iter_mut() {
        glyph.syllable = 0;
    }

    let mut serial = Serial::FIRST;
    let mut rest = &indices[..];
    while let Some(&from) = rest.first() {
        let categories = rest.iter().map(|&i| info.at(usize::from(i)).category);
        let (length, kind) = USE.longest(categories).unwrap_or((1, usyl::NON_CLUSTER));
        buffer.has_broken_syllable |= kind == usyl::BROKEN;
        rest = rest.get(length..).unwrap_or_default();
        let to = rest.first().map_or(info.len(), |&next| usize::from(next));
        let syllable = serial.next(kind);
        for glyph in info.get_mut(usize::from(from)..to).unwrap_or_default() {
            glyph.syllable = syllable;
        }
    }
}

/// The joining form of a syllable, an index into `Plan::use_topographical_masks`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Isol,
    Init,
    Medi,
    Fina,
}

/// setup_topographical_masks(): isol, init, medi and fina by syllable joining.
fn setup_topographical_masks(masks: &[u32; 4], buffer: &mut Buffer) {
    let all_masks = masks.iter().fold(0, |all, mask| all | mask);
    if all_masks == 0 {
        return;
    }
    let set_form = |buffer: &mut Buffer, start, end, form| {
        let mask = masks.get(form as usize).map_or(0, |&mask| mask);
        for glyph in glyphs(buffer, start, end) {
            glyph.mask = glyph.mask & !all_masks | mask;
        }
    };
    // The syllable before: where it starts, and its form if it can join.
    let mut last_start = 0;
    let mut last_form = None;
    for_each_syllable(buffer, |buffer, start, end| {
        let kind = buffer.info.at(start).syllable_type();
        if matches!(kind, usyl::HIEROGLYPH | usyl::NON_CLUSTER) {
            last_form = None;
        } else {
            let joined = match last_form {
                Some(Form::Fina) => Some(Form::Medi),
                Some(Form::Isol) => Some(Form::Init),
                _ => None,
            };
            if let Some(form) = joined {
                set_form(buffer, last_start, start, form);
            }
            let form = if joined.is_some() {
                Form::Fina
            } else {
                Form::Isol
            };
            set_form(buffer, start, end, form);
            last_form = Some(form);
        }
        last_start = start;
    });
}

/// A substituted glyph among those that may form repha is one.
pub fn record_rphf(plan: &Plan, buffer: &mut Buffer) {
    let mask = plan.use_rphf_mask;
    if mask == 0 {
        return;
    }
    for_each_syllable(buffer, |buffer, start, end| {
        let formed = glyphs(buffer, start, end)
            .iter_mut()
            .take_while(|g| g.mask & mask != 0)
            .find(|g| g.substituted());
        if let Some(glyph) = formed {
            glyph.category = ucat::R;
        }
    });
}

/// The first glyph that pref substituted moves like a pre-base vowel.
pub fn record_pref(buffer: &mut Buffer) {
    for_each_syllable(buffer, |buffer, start, end| {
        let glyphs = glyphs(buffer, start, end);
        if let Some(glyph) = glyphs.iter_mut().find(|g| g.substituted()) {
            glyph.category = ucat::VPre;
        }
    });
}

pub fn reorder(face: &Face, buffer: &mut Buffer) {
    let circle = Circle {
        broken: usyl::BROKEN,
        category: ucat::B,
        position: 0,
        repha: ucat::R,
    };
    insert_dotted_circles(face, buffer, &circle);
    if buffer.successful {
        for_each_syllable(buffer, reorder_syllable);
    }
}

fn reorder_syllable(buffer: &mut Buffer, start: usize, end: usize) {
    let first = buffer.info.at(start);
    if !matches!(
        first.syllable_type(),
        usyl::VIRAMA_TERMINATED
            | usyl::SAKOT_TERMINATED
            | usyl::STANDARD
            | usyl::SYMBOL
            | usyl::BROKEN
    ) {
        return;
    }

    // A repha moves towards the end, before the first post-base glyph.
    if first.category == ucat::R && end - start > 1 {
        let after = glyphs(buffer, start + 1, end);
        let to = after.iter().position(is_post_base).unwrap_or(after.len());
        buffer.move_glyph(start, start + to);
    }

    // Pre-base vowels move to the start, or after the last halant.
    let mut to = start;
    for i in start..end {
        let glyph = buffer.info.at(i);
        if is_halant(&glyph) {
            to = i + 1;
        } else if matches!(glyph.category, ucat::VPre | ucat::VMPre)
            && glyph.lig_comp() == 0
            && to < i
        {
            buffer.move_glyph(i, to);
        }
    }
}
