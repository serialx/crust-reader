#![forbid(unsafe_code)]
//! Whether a lookup would substitute a glyph sequence (hb_ot_layout_lookup_would_substitute),
//! which the Indic shaper uses to find base consonants and reph.

use super::{
    context::{Layout, Rule},
    iter::{Kind, Sequence},
};
use crate::{
    digest::Digest,
    face::{subtable, subtable_count, Face},
    lookup_type::{gsub, resolve_extension, Gsub},
    plan::{Plan, WouldFeature},
    table::{class_of, coverage_index, Table},
};

impl Plan {
    /// Whether the lookups of the stage of `feature` would substitute `glyphs`.
    pub fn would_substitute(&self, face: &Face, feature: WouldFeature, glyphs: &[u32]) -> bool {
        self.would_lookups(feature).any(|i| {
            // Without filters, every lookup may start at any glyph.
            let digest = self.settings(face, Gsub, i).digest.unwrap_or(Digest::ANY);
            let index = self.lookups[Gsub].at(i).index;
            would_substitute(face, index, &digest, glyphs, self.zero_context())
        })
    }
}

/// Whether GSUB lookup `index` would substitute `glyphs`. `digest` is its `lookup_digest`.
/// `zero_context`: only by a rule without backtrack and lookahead.
pub fn would_substitute(
    face: &Face,
    index: u16,
    digest: &Digest,
    glyphs: &[u32],
    zero_context: bool,
) -> bool {
    let Some(&first) = glyphs.first() else {
        return false;
    };
    if !digest.may_have(first) {
        return false;
    }
    let question = Question {
        glyphs,
        first,
        zero_context,
    };
    let lookup = face.lookup(Gsub, u32::from(index));
    (0..subtable_count(lookup)).any(|i| question.ask(lookup.u16(0), subtable(lookup, i)))
}

struct Question<'a> {
    glyphs: &'a [u32],
    first: u32,
    zero_context: bool,
}

impl Question<'_> {
    fn ask(&self, kind: u16, subtable: Table) -> bool {
        let (kind, st) = resolve_extension(Gsub, kind, subtable);
        let index = || coverage_index(st.offset16(2), self.first);
        match kind {
            gsub::SINGLE | gsub::MULTIPLE | gsub::ALTERNATE | gsub::REVERSE_CHAIN => {
                self.glyphs.len() == 1 && index().is_some()
            }
            gsub::LIGATURE => index().is_some_and(|index| {
                any_in_set(st, 4, index, |ligature| {
                    self.matches(ligature.u16(2), Kind::Glyph, ligature, 4)
                })
            }),
            gsub::CONTEXT => self.context(st, false),
            gsub::CHAIN => self.context(st, true),
            _ => false,
        }
    }

    fn context(&self, st: Table, chain: bool) -> bool {
        let rule = |table, layout, kind| {
            let rule = Rule::read(table, chain, layout);
            (!self.zero_context || (rule.backtrack.count == 0 && rule.lookahead.count == 0))
                && self.matches(rule.input.count, kind, table, rule.input.values)
        };
        match st.u16(0) {
            1 => coverage_index(st.offset16(2), self.first).is_some_and(|index| {
                any_in_set(st, 4, index, |table| rule(table, Layout::Rule, Kind::Glyph))
            }),
            2 => {
                let (class_def, sets) = if chain { (6, 10) } else { (4, 6) };
                let class_def = st.offset16(class_def);
                let class = u32::from(class_of(class_def, self.first));
                any_in_set(st, sets, class, |table| {
                    rule(table, Layout::Rule, Kind::Class(class_def))
                })
            }
            3 => rule(st, Layout::Subtable, Kind::Coverage),
            _ => false,
        }
    }

    /// Whether the input is `count` glyphs, of which all but the first match these values.
    fn matches(&self, count: u16, kind: Kind, table: Table, offset: u32) -> bool {
        let mut values = Sequence {
            kind,
            table,
            offset,
        };
        self.glyphs.len() == usize::from(count)
            && self.glyphs.iter().skip(1).all(|&glyph| {
                let matches = values.matches(glyph);
                values.advance();
                matches
            })
    }
}

/// Whether `test` holds for a table of set `index`. The number of sets is at `count_at` in
/// `st`, followed by their offsets.
fn any_in_set<'a>(
    st: Table<'a>,
    count_at: u32,
    index: u32,
    test: impl Fn(Table<'a>) -> bool,
) -> bool {
    if index >= u32::from(st.u16(count_at)) {
        return false;
    }
    let set = st.offset16(count_at + 2 + 2 * index);
    (0..u32::from(set.u16(0))).any(|i| test(set.offset16(2 + 2 * i)))
}
