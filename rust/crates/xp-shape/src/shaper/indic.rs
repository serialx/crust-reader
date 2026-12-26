#![forbid(unsafe_code)]
//! The Indic shaper: syllables, then the initial and final reordering around the basic-shaping
//! GSUB features. A port of HarfBuzz's hb-ot-shaper-indic.cc; see there for the history behind
//! each rule (Uniscribe compatibility notes, bug links).

use super::{
    syllables::{for_each_syllable, glyphs, insert_dotted_circles, Circle, Serial, INDIC},
    unicode::char_data,
    Lookups,
};
use crate::{
    buffer::{gc, props, Buffer, GlyphInfo},
    categories::{icat, ipos, isyl, BlwfMode, IndicConfig, RephMode},
    digest::Digest,
    face::Face,
    lookup_type::Gsub,
    plan::{Plan, Script, WouldFeature},
    sort::stable_sort,
};

fn is_joiner_category(category: u8) -> bool {
    matches!(category, icat::ZWJ | icat::ZWNJ)
}
fn is_matra_category(category: u8) -> bool {
    matches!(category, icat::M | icat::MPst)
}

// If a glyph ligated, all bets are off: it has no category any more.
fn is(glyph: &GlyphInfo, category: u8) -> bool {
    glyph.category == category && !glyph.ligated()
}
fn is_consonant(glyph: &GlyphInfo) -> bool {
    matches!(
        glyph.category,
        icat::C | icat::CS | icat::Ra | icat::CM | icat::V | icat::PLACEHOLDER | icat::DOTTEDCIRCLE
    ) && !glyph.ligated()
}
fn is_joiner(glyph: &GlyphInfo) -> bool {
    is_joiner_category(glyph.category) && !glyph.ligated()
}
fn is_halant(glyph: &GlyphInfo) -> bool {
    is(glyph, icat::H)
}
fn is_matra_or_halant(glyph: &GlyphInfo) -> bool {
    (is_matra_category(glyph.category) || glyph.category == icat::H) && !glyph.ligated()
}

fn add_mask(glyphs: &mut [GlyphInfo], mask: u32) {
    for glyph in glyphs {
        glyph.mask |= mask;
    }
}

fn set_position(buffer: &mut Buffer, i: usize, position: u8) {
    if let Some(glyph) = buffer.info.get_mut(i) {
        glyph.position = position;
    }
}

pub fn setup_masks(buffer: &mut Buffer) {
    for glyph in buffer.info.iter_mut() {
        let data = char_data(glyph.codepoint);
        glyph.category = data.indic_category;
        glyph.position = data.indic_position;
    }
}

pub fn setup_syllables(buffer: &mut Buffer) {
    let mut serial = Serial::FIRST;
    let mut rest = &mut buffer.info[..];
    while !rest.is_empty() {
        let (length, kind) = INDIC
            .longest(rest.iter().map(|g| g.category))
            .unwrap_or((1, isyl::NON_INDIC));
        buffer.has_broken_syllable |= kind == isyl::BROKEN;
        let syllable = serial.next(kind);
        let Some((found, after)) = rest.split_at_mut_checked(length) else {
            return;
        };
        for glyph in found {
            glyph.syllable = syllable;
        }
        rest = after;
    }
}

/// What reordering needs to know about the run.
struct Indic<'a, L: ?Sized> {
    lookups: &'a L,
    face: &'a Face<'a>,
    plan: &'a Plan,
    config: &'a IndicConfig,
}

impl<L: Lookups + ?Sized> Indic<'_, L> {
    fn would_substitute(&self, feature: WouldFeature, glyphs: &[u32]) -> bool {
        self.plan.would_lookups(feature).any(|i| {
            // Without filters, every lookup may start at any glyph.
            let settings = self.plan.settings(self.face, Gsub, i);
            let digest = settings.digest.unwrap_or(Digest::ANY);
            let index = self.plan.lookups[Gsub].at(i).index;
            let zero_context = self.plan.zero_context();
            self.lookups
                .would_substitute(self.face, index, &digest, glyphs, zero_context)
        })
    }

    /// consonant_position_from_face()
    fn consonant_position(&self, consonant: u32, virama: u32) -> u8 {
        let would = |feature| {
            self.would_substitute(feature, &[virama, consonant])
                || self.would_substitute(feature, &[consonant, virama])
        };
        if would(WouldFeature::Blwf) || would(WouldFeature::Vatu) {
            ipos::BELOW_C
        } else if would(WouldFeature::Pstf) || would(WouldFeature::Pref) {
            ipos::POST_C
        } else {
            ipos::BASE_C
        }
    }

    /// The font's virama glyph, if it has one.
    fn virama_glyph(&self) -> Option<u32> {
        self.face.nominal_glyph(self.config.virama)
    }

    /// Whether the syllable starts with a reph: how many glyphs form it.
    fn reph_length(&self, info: &[GlyphInfo]) -> Option<usize> {
        let explicit = self.config.reph_mode == RephMode::Explicit;
        if let (true, [a, b, c, ..]) = (self.plan.indic_masks.rphf != 0, info) {
            let formed = match self.config.reph_mode {
                RephMode::Implicit => !is_joiner(c),
                RephMode::Explicit => c.category == icat::ZWJ,
                RephMode::LogRepha => false,
            };
            if formed {
                let would = |glyphs: &[u32]| self.would_substitute(WouldFeature::Rphf, glyphs);
                let (a, b, c) = (a.codepoint, b.codepoint, c.codepoint);
                return (would(&[a, b]) || (explicit && would(&[a, b, c]))).then_some(2);
            }
        }
        let encoded = self.config.reph_mode == RephMode::LogRepha
            && info.first().is_some_and(|g| g.category == icat::Repha);
        encoded.then_some(1)
    }

    /// Initial reordering step 1: the base consonant, searching back from the end past
    /// consonants with below- or post-base forms, and whether the syllable starts with a reph.
    /// Positions here count from the start of the syllable.
    fn find_base(&self, info: &[GlyphInfo]) -> (usize, bool) {
        let end = info.len();
        let mut base = end;
        let mut limit = 0;
        let reph = self.reph_length(info);
        if let Some(length) = reph {
            let after = info.get(length..).unwrap_or_default();
            limit = length + after.iter().take_while(|g| is_joiner(g)).count();
            base = 0;
        }
        let mut seen_below = false;
        // At least the last glyph, also when nothing follows the reph.
        let first = limit.min(end.saturating_sub(1));
        for i in (first..end).rev() {
            let Some(glyph) = info.get(i) else { break };
            if is_consonant(glyph) {
                base = i;
                match glyph.position {
                    ipos::BELOW_C => seen_below = true,
                    ipos::POST_C if !seen_below => {}
                    _ => break,
                }
            } else if glyph.category == icat::ZWJ
                && i.checked_sub(1)
                    .and_then(|before| info.get(before))
                    .is_some_and(|before| before.category == icat::H)
            {
                // A ZWJ after a halant stops the search and asks for a half form.
                break;
            }
        }
        // Without another consonant Ra is the base.
        (base, reph.is_some() && !(base == 0 && limit <= 2))
    }

    /// Steps 2 and 3 (matras were decomposed and marks ordered by normalization): each glyph's
    /// position, so sorting puts it in visual order.
    fn assign_positions(
        &self,
        buffer: &mut Buffer,
        start: usize,
        end: usize,
        base: usize,
        has_reph: bool,
    ) {
        for glyph in glyphs(buffer, start, base) {
            glyph.position = glyph.position.min(ipos::PRE_C);
        }
        if base < end {
            set_position(buffer, base, ipos::BASE_C);
        }
        if has_reph {
            set_position(buffer, start, ipos::RA_TO_BECOME_REPH);
        }

        // Old-spec fonts: move the first post-base halant after the last consonant.
        if self.plan.is_old_spec {
            let after_base = glyphs(buffer, base + 1, end);
            if let Some(halant) = after_base.iter().position(|g| g.category == icat::H) {
                let disallow_double_halants = self.plan.script == Script::Kannada;
                let after_halant = after_base.get(halant + 1..).unwrap_or_default();
                let last = after_halant.iter().rposition(|g| {
                    is_consonant(g) || (disallow_double_halants && g.category == icat::H)
                });
                if let Some(last) = last {
                    if after_halant
                        .get(last)
                        .is_some_and(|g| g.category != icat::H)
                    {
                        let from = base + 1 + halant;
                        buffer.move_glyph(from, from + 1 + last);
                    }
                }
            }
        }

        let info = glyphs(buffer, start, end);
        attach_marks(info);
        attach_to_consonants(info, base - start);
    }

    /// Feature masks: reph, half and below forms before the base, below, above and post forms
    /// after it, pre-base-reordering Ra, and ZWNJ blocking half forms. Positions count from the
    /// start of the syllable.
    fn set_masks(&self, info: &mut [GlyphInfo], base: usize) {
        let masks = &self.plan.indic_masks;
        for glyph in info
            .iter_mut()
            .take_while(|g| g.position == ipos::RA_TO_BECOME_REPH)
        {
            glyph.mask |= masks.rphf;
        }
        let (before, after) = info.split_at_mut_checked(base).unwrap_or_default();
        let after = after.get_mut(1..).unwrap_or_default();
        let mut mask = masks.half;
        if !self.plan.is_old_spec && self.config.blwf_mode == BlwfMode::PreAndPost {
            mask |= masks.blwf;
        }
        add_mask(before, mask);
        add_mask(after, masks.blwf | masks.abvf | masks.pstf);

        if self.plan.is_old_spec && self.plan.script == Script::Devanagari {
            // Old-spec eyelash Ra.
            for i in 0..before.len() {
                if let Some([ra, halant, after @ ..]) = before.get_mut(i..) {
                    if ra.category == icat::Ra
                        && halant.category == icat::H
                        && after.first().is_none_or(|g| g.category != icat::ZWJ)
                    {
                        ra.mask |= masks.blwf;
                        halant.mask |= masks.blwf;
                    }
                }
            }
        }

        if masks.pref != 0 {
            // A Halant,Ra sequence to reorder before the base.
            let would = |pair: &[GlyphInfo]| match pair {
                [a, b] => self.would_substitute(WouldFeature::Pref, &[a.codepoint, b.codepoint]),
                _ => false,
            };
            if let Some(i) = after.windows(2).position(would) {
                add_mask(after.get_mut(i..i + 2).unwrap_or_default(), masks.pref);
            }
        }

        // ZWNJ disables HALF on what precedes it, back to the consonant.
        for i in 1..info.len() {
            let Some((joiner, before)) = info.get_mut(..=i).and_then(<[_]>::split_last_mut) else {
                return;
            };
            if joiner.category == icat::ZWNJ && !joiner.ligated() {
                for glyph in before.iter_mut().rev() {
                    glyph.mask &= !masks.half;
                    if is_consonant(glyph) {
                        break;
                    }
                }
            }
        }
    }

    /// initial_reordering_consonant_syllable()
    fn initial_reordering(&self, buffer: &mut Buffer, start: usize, end: usize) {
        let info = glyphs(buffer, start, end);
        // Kannada Ra,H,ZWJ behaves like Ra,ZWJ,H (legacy usage).
        if let (Script::Kannada, [ra, halant, joiner, ..]) = (self.plan.script, &mut *info) {
            if is(ra, icat::Ra) && is(halant, icat::H) && is(joiner, icat::ZWJ) {
                core::mem::swap(halant, joiner);
            }
        }
        let (base, has_reph) = self.find_base(info);
        self.assign_positions(buffer, start, end, start + base, has_reph);
        let info = glyphs(buffer, start, end);
        let base = sort_syllable(info);
        self.set_masks(info, base);
    }

    fn final_reordering(&self, buffer: &mut Buffer, virama: Option<u32>, start: usize, end: usize) {
        // Recover a halant whose category ligation and multiplication lost.
        if let Some(virama) = virama {
            for glyph in glyphs(buffer, start, end) {
                if glyph.codepoint == virama && glyph.ligated() && glyph.multiplied() {
                    glyph.category = icat::H;
                    glyph.glyph_props &= !(props::LIGATED | props::MULTIPLIED);
                }
            }
        }

        let mut try_pref = self.plan.indic_masks.pref != 0;
        let mut base = self.find_base_again(buffer, start, end, &mut try_pref);
        if start + 1 < end && start < base {
            base = self.reorder_matras(buffer, start, end, base);
        }
        let first = buffer.info.at(start);
        if start + 1 < end
            && first.position == ipos::RA_TO_BECOME_REPH
            && (first.category == icat::Repha) != first.ligated_and_didnt_multiply()
        {
            let to = self.reph_target(&buffer.info, start, end, base);
            buffer.move_glyph(start, to);
            if start < base && base <= to {
                base -= 1;
            }
        }
        if try_pref {
            self.reorder_pref(buffer, start, end, base);
        }

        // 'init' for a left matra at the start of a word.
        if buffer.info.at(start).position == ipos::PRE_M {
            let in_word = start.checked_sub(1).is_some_and(|before| {
                let category = buffer.info.at(before).gen_cat();
                (gc::FORMAT..=gc::NON_SPACING_MARK).contains(&category)
            });
            if !in_word {
                add_mask(glyphs(buffer, start, start + 1), self.plan.indic_masks.init);
            }
        }
    }

    /// Whether the script keeps pre-base glyphs where they are among matras and halants.
    fn is_malayalam_or_tamil(&self) -> bool {
        matches!(self.plan.script, Script::Malayalam | Script::Tamil)
    }

    /// The base after the basic features ran. Clears `try_pref` when there is a pref candidate
    /// that formed nothing.
    fn find_base_again(
        &self,
        buffer: &mut Buffer,
        start: usize,
        end: usize,
        try_pref: &mut bool,
    ) -> usize {
        let found = glyphs(buffer, start, end)
            .iter()
            .position(|g| g.position >= ipos::BASE_C);
        let mut base = found.map_or(end, |i| start + i);
        if base < end {
            if *try_pref {
                let mask = self.plan.indic_masks.pref;
                let after = glyphs(buffer, base + 1, end);
                if let Some(i) = after.iter().position(|g| g.mask & mask != 0) {
                    let candidate = after.get(i..).unwrap_or_default();
                    let formed = candidate
                        .first()
                        .is_some_and(|g| g.substituted() && g.ligated_and_didnt_multiply());
                    if !formed {
                        // The base is around here.
                        let halants = candidate.iter().take_while(|g| is_halant(g)).count();
                        base += 1 + i + halants;
                        if base < end {
                            set_position(buffer, base, ipos::BASE_C);
                        }
                        *try_pref = false;
                    }
                }
            }
            if base < end {
                if self.plan.script == Script::Malayalam {
                    base = skip_unformed_below_forms(buffer, base, end);
                }
                if start < base && buffer.info.at(base).position > ipos::BASE_C {
                    base -= 1;
                }
            }
        }
        if base == end && start < base && is(&buffer.info.at(base - 1), icat::ZWJ) {
            base -= 1;
        }
        if base < end {
            while start < base
                && matches!(buffer.info.at(base).category, icat::N | icat::H)
                && !buffer.info.at(base).ligated()
            {
                base -= 1;
            }
        }
        base
    }

    /// Moves pre-base matras closer to the main consonant; returns the new base. The syllable
    /// has two glyphs or more and does not start with the base.
    fn reorder_matras(
        &self,
        buffer: &mut Buffer,
        start: usize,
        end: usize,
        mut base: usize,
    ) -> usize {
        let mut to = if base == end { base - 2 } else { base - 1 };
        if !self.is_malayalam_or_tamil() {
            loop {
                while to > start && !is_matra_or_halant(&buffer.info.at(to)) {
                    to -= 1;
                }
                let glyph = buffer.info.at(to);
                if !is_halant(&glyph) || glyph.position == ipos::PRE_M {
                    to = start; // no move
                } else if to + 1 < end && buffer.info.at(to + 1).category == icat::ZWJ && to > start
                {
                    to -= 1; // a ZWJ after the halant: keep searching
                    continue;
                }
                break;
            }
        }
        if start < to && buffer.info.at(to).position != ipos::PRE_M {
            for from in (start..to).rev() {
                if buffer.info.at(from).position == ipos::PRE_M {
                    if from < base && base <= to {
                        base -= 1;
                    }
                    buffer.move_glyph(from, to);
                    to -= 1;
                }
            }
        }
        base
    }

    /// Where the reph at `start` moves to.
    fn reph_target(&self, info: &[GlyphInfo], start: usize, end: usize, base: usize) -> usize {
        let at = |i: usize| info.get(i).copied().unwrap_or_default();
        // Steps 2 and 5: after the first explicit halant between the first post-reph consonant
        // and the last main consonant.
        if let Some(halant) = (start + 1..base).find(|&i| is_halant(&at(i))) {
            let joined = halant + 1 < base && is_joiner(&at(halant + 1));
            return halant + usize::from(joined);
        }
        // The last glyph from the base on before one that stops the reph.
        let before = |stops: fn(u8) -> bool| {
            let more = (base + 1..end).take_while(|&i| !stops(at(i).position));
            base + more.count()
        };
        if base < end {
            match self.config.reph_pos {
                // Step 3: after the main consonant.
                ipos::AFTER_MAIN => return before(|position| position > ipos::AFTER_MAIN),
                // Step 4: before the first post-base consonant.
                ipos::AFTER_SUB => {
                    return before(|position| {
                        matches!(position, ipos::POST_C | ipos::AFTER_POST | ipos::SMVD)
                    })
                }
                _ => {}
            }
        }
        // Step 6: the end of the syllable.
        let mut to = end - 1;
        while to > start && at(to).position == ipos::SMVD {
            to -= 1;
        }
        // Before a trailing halant when a matra precedes it, so they interact.
        if is_halant(&at(to)) {
            let mut i = base + 1;
            while i < to {
                if is_matra_category(at(i).category) {
                    to -= 1;
                }
                i += 1;
            }
        }
        to
    }

    /// Moves a pre-base-reordering consonant before the base, if its pref form formed.
    fn reorder_pref(&self, buffer: &mut Buffer, start: usize, end: usize, base: usize) {
        let mask = self.plan.indic_masks.pref;
        let after = glyphs(buffer, base + 1, end);
        let Some(i) = after.iter().position(|g| g.mask & mask != 0) else {
            return;
        };
        let from = base + 1 + i;
        if !buffer.info.at(from).ligated_and_didnt_multiply() {
            return;
        }
        let mut to = base;
        if !self.is_malayalam_or_tamil() {
            while to > start && !is_matra_or_halant(&buffer.info.at(to - 1)) {
                to -= 1;
            }
        }
        if to > start
            && is_halant(&buffer.info.at(to - 1))
            && to < end
            && is_joiner(&buffer.info.at(to))
        {
            to += 1;
        }
        buffer.move_glyph(from, to);
    }
}

/// Gives misc marks the position of the character before them, to move with it.
fn attach_marks(info: &mut [GlyphInfo]) {
    let mut last_position = ipos::START;
    for i in 0..info.len() {
        let Some((glyph, before)) = info.get_mut(..=i).and_then(<[_]>::split_last_mut) else {
            return;
        };
        if is_joiner_category(glyph.category)
            || matches!(glyph.category, icat::N | icat::RS | icat::CM | icat::H)
        {
            glyph.position = last_position;
            if glyph.category == icat::H && glyph.position == ipos::PRE_M {
                // Uniscribe doesn't move the halant with a left matra.
                let other = before.iter().rev().find(|g| g.position != ipos::PRE_M);
                if let Some(other) = other {
                    glyph.position = other.position;
                }
            }
        } else if glyph.position != ipos::SMVD {
            if let (icat::MPst, Some(sign)) = (glyph.category, before.last_mut()) {
                if sign.category == icat::SM {
                    sign.position = glyph.position;
                }
            }
            last_position = glyph.position;
        }
    }
}

/// Post-base consonants own anything before them since the last consonant or matra.
fn attach_to_consonants(info: &mut [GlyphInfo], base: usize) {
    let mut owned = base + 1;
    for i in base + 1..info.len() {
        let Some((glyph, before)) = info.get_mut(..=i).and_then(<[_]>::split_last_mut) else {
            return;
        };
        if is_consonant(glyph) {
            for other in before.get_mut(owned..).unwrap_or_default() {
                if other.position < ipos::SMVD {
                    other.position = glyph.position;
                }
            }
        } else if !is_matra_category(glyph.category) {
            continue;
        }
        owned = i + 1;
    }
}

/// Sorts the syllable by position; returns the base's new index. A run of left matras is
/// flipped back into logical order.
fn sort_syllable(info: &mut [GlyphInfo]) -> usize {
    stable_sort(info, |a, b| a.position < b.position);
    let base = info.iter().position(|g| g.position == ipos::BASE_C);
    let base = base.unwrap_or(info.len());
    // After sorting the left matras are next to each other.
    let mut matras = info
        .get_mut(..base)
        .unwrap_or_default()
        .split_mut(|g| g.position != ipos::PRE_M)
        .find(|matras| !matras.is_empty())
        .unwrap_or_default();
    if matras.len() > 1 {
        matras.reverse();
        // Reverse back nuktas, etc.
        while let Some(i) = matras.iter().position(|g| is_matra_category(g.category)) {
            let Some((one, rest)) = matras.split_at_mut_checked(i + 1) else {
                break;
            };
            one.reverse();
            matras = rest;
        }
    }
    base
}

/// Malayalam: the base behind unformed below- (but not post-) forms.
fn skip_unformed_below_forms(buffer: &mut Buffer, mut base: usize, end: usize) -> usize {
    let after_joiners = |buffer: &Buffer, mut i: usize| {
        while i < end && is_joiner(&buffer.info.at(i)) {
            i += 1;
        }
        i
    };
    let mut i = base + 1;
    while i < end {
        i = after_joiners(buffer, i);
        if i == end || !is_halant(&buffer.info.at(i)) {
            break;
        }
        i = after_joiners(buffer, i + 1);
        if i < end {
            let glyph = buffer.info.at(i);
            if is_consonant(&glyph) && glyph.position == ipos::BELOW_C {
                base = i;
                set_position(buffer, base, ipos::BASE_C);
            }
        }
        i += 1;
    }
    base
}

pub fn initial_reordering<L: Lookups + ?Sized>(
    lookups: &L,
    face: &Face,
    plan: &Plan,
    buffer: &mut Buffer,
) {
    let Some(config) = plan.indic_config else {
        return;
    };
    let indic = Indic {
        lookups,
        face,
        plan,
        config,
    };
    // update_consonant_positions_indic()
    if let Some(virama) = indic.virama_glyph() {
        for glyph in buffer.info.iter_mut() {
            if glyph.position == ipos::BASE_C {
                glyph.position = indic.consonant_position(glyph.codepoint, virama);
            }
        }
    }
    let circle = Circle {
        broken: isyl::BROKEN,
        category: icat::DOTTEDCIRCLE,
        position: ipos::END,
        repha: icat::Repha,
    };
    insert_dotted_circles(face, buffer, &circle);
    if !buffer.successful {
        return;
    }
    for_each_syllable(buffer, |buffer, start, end| {
        if matches!(
            buffer.info.at(start).syllable_type(),
            isyl::VOWEL | isyl::CONSONANT | isyl::BROKEN | isyl::STANDALONE
        ) {
            indic.initial_reordering(buffer, start, end);
        }
    });
}

pub fn final_reordering<L: Lookups + ?Sized>(
    lookups: &L,
    face: &Face,
    plan: &Plan,
    buffer: &mut Buffer,
) {
    let Some(config) = plan.indic_config else {
        return;
    };
    let indic = Indic {
        lookups,
        face,
        plan,
        config,
    };
    let virama = indic.virama_glyph();
    for_each_syllable(buffer, |buffer, start, end| {
        indic.final_reordering(buffer, virama, start, end);
    });
}
