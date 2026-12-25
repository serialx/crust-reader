//! Fonts with random lookups of every type and format, which nest up to and past the limit.

use shape_diff::Rng;

const GLYPHS: u16 = 140;

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A table under construction: 16-bit fields, and subtables that they point to.
#[derive(Default)]
struct Builder {
    fields: Vec<Field>,
    subtables: Vec<Vec<u8>>,
}

enum Field {
    Value(u16),
    Offset(usize),
}

impl Builder {
    fn new(values: &[u16]) -> Self {
        let mut out = Self::default();
        out.values(values);
        out
    }
    fn values(&mut self, values: &[u16]) {
        self.fields.extend(values.iter().map(|&v| Field::Value(v)));
    }
    fn offset(&mut self, subtable: Vec<u8>) {
        self.fields.push(Field::Offset(self.subtables.len()));
        self.subtables.push(subtable);
    }
    /// An offset of zero for `None`.
    fn optional(&mut self, subtable: Option<Vec<u8>>) {
        match subtable {
            Some(subtable) => self.offset(subtable),
            None => self.values(&[0]),
        }
    }
    /// A count, then as many offsets.
    fn list(&mut self, subtables: Vec<Vec<u8>>) {
        self.values(&[subtables.len() as u16]);
        for subtable in subtables {
            self.offset(subtable);
        }
    }
    /// Offsets past 64 KB are cut off, which makes a damaged font; `random_font` refuses those.
    fn build(self) -> Vec<u8> {
        let mut at = 2 * self.fields.len();
        let offsets: Vec<_> = self
            .subtables
            .iter()
            .map(|subtable| {
                let offset = at;
                at += subtable.len();
                offset as u16
            })
            .collect();
        let mut out: Vec<u8> = self
            .fields
            .iter()
            .flat_map(|field| match *field {
                Field::Value(value) => value.to_be_bytes(),
                Field::Offset(i) => offsets[i].to_be_bytes(),
            })
            .collect();
        out.extend(self.subtables.concat());
        out
    }
}

struct Maker<'a> {
    rng: &'a mut Rng,
    /// The few glyphs that most lookups are about, sorted.
    glyphs: Vec<u16>,
    lookups: usize,
    /// Nested lookups come later in the list than the one that asks for them, so none loops.
    after: Option<usize>,
}

impl Maker<'_> {
    fn glyph(&mut self) -> u16 {
        self.rng.pick(&self.glyphs)
    }
    /// At least `least` of the glyphs, sorted.
    fn some_glyphs(&mut self, least: usize) -> Vec<u16> {
        let mut out = self.glyphs.clone();
        let keep = least + self.rng.below(out.len() - least + 1);
        while out.len() > keep {
            out.remove(self.rng.below(out.len()));
        }
        out
    }
    fn coverage(&mut self, glyphs: &[u16]) -> Vec<u8> {
        if self.rng.one_in(2) {
            let mut out = vec![1, glyphs.len() as u16];
            out.extend(glyphs);
            return words(&out);
        }
        let mut out = vec![2, glyphs.len() as u16];
        for (i, &glyph) in glyphs.iter().enumerate() {
            out.extend([glyph, glyph, i as u16]);
        }
        words(&out)
    }
    fn some_coverage(&mut self) -> Vec<u8> {
        let glyphs = self.some_glyphs(3);
        self.coverage(&glyphs)
    }
    /// Classes 0 to `classes - 1`.
    fn class_def(&mut self, classes: usize) -> Vec<u8> {
        let mut out;
        if self.rng.one_in(2) {
            out = vec![1, 0, 130];
            out.extend((0..130).map(|_| self.rng.below(classes) as u16));
        } else {
            out = vec![2, 26];
            for i in 0..26 {
                out.extend([5 * i, 5 * i + 4, self.rng.below(classes) as u16]);
            }
        }
        words(&out)
    }
    fn values(&mut self, from: &[u16], count: usize) -> Vec<u16> {
        (0..count).map(|_| self.rng.pick(from)).collect()
    }

    /// Records of 1 to 4 nested lookups for a rule with `input` glyphs, after their count.
    fn nested(&mut self, input: usize) -> Vec<u16> {
        let count = 1 + self.rng.below(4);
        let mut out = vec![count as u16];
        for _ in 0..count {
            let past_the_end = usize::from(self.rng.one_in(20));
            let lookup = match self.after {
                Some(i) if i + 1 < self.lookups => i + 1 + self.rng.below(self.lookups - i - 1),
                Some(_) => self.lookups - 1,
                None => self.rng.below(self.lookups),
            };
            out.extend([self.rng.below(input + past_the_end) as u16, lookup as u16]);
        }
        out
    }

    /// A rule of context formats 1 and 2 with these glyphs or classes.
    fn rule(&mut self, chain: bool, from: &[u16]) -> Vec<u8> {
        let input = if self.rng.one_in(40) {
            60 + self.rng.below(8)
        } else {
            1 + self.rng.below(4)
        };
        let nested = self.nested(input);
        let mut out = Vec::new();
        if chain {
            let backtrack = self.rng.below(2);
            let lookahead = self.rng.below(2);
            out.push(backtrack as u16);
            out.extend(self.values(from, backtrack));
            out.push(input as u16);
            out.extend(self.values(from, input - 1));
            out.push(lookahead as u16);
            out.extend(self.values(from, lookahead));
            out.extend(nested);
        } else {
            out.extend([input as u16, nested[0]]);
            out.extend(self.values(from, input - 1));
            out.extend(&nested[1..]);
        }
        words(&out)
    }

    fn rule_set(&mut self, chain: bool, from: &[u16]) -> Vec<u8> {
        let rules = (0..1 + self.rng.below(3))
            .map(|_| self.rule(chain, from))
            .collect();
        let mut out = Builder::default();
        out.list(rules);
        out.build()
    }

    fn context(&mut self, chain: bool) -> Vec<u8> {
        let format = self.rng.pick(&[1, 2, 3, 3]);
        let mut out = Builder::new(&[format]);
        match format {
            1 => {
                let covered = self.some_glyphs(2);
                let from = self.glyphs.clone();
                let coverage = self.coverage(&covered);
                out.offset(coverage);
                out.list(
                    covered
                        .iter()
                        .map(|_| self.rule_set(chain, &from))
                        .collect(),
                );
            }
            2 => {
                let coverage = self.some_coverage();
                out.offset(coverage);
                for _ in 0..if chain { 3 } else { 1 } {
                    let class_def = self.class_def(3);
                    out.offset(class_def);
                }
                out.list((0..3).map(|_| self.rule_set(chain, &[0, 1, 2])).collect());
            }
            _ => {
                let input = 1 + self.rng.below(4);
                let nested = self.nested(input);
                let mut part = |out: &mut Builder, count: usize| {
                    for _ in 0..count {
                        let coverage = self.some_coverage();
                        out.offset(coverage);
                    }
                };
                if chain {
                    for count in [input % 3, input, (input + usize::from(nested[1])) % 3] {
                        out.values(&[count as u16]);
                        part(&mut out, count);
                    }
                    out.values(&nested);
                } else {
                    out.values(&[input as u16, nested[0]]);
                    part(&mut out, input);
                    out.values(&nested[1..]);
                }
            }
        }
        out.build()
    }

    /// A subtable with a coverage table, then one offset for each covered glyph.
    fn sets(&mut self, mut set: impl FnMut(&mut Self) -> Vec<u8>) -> Vec<u8> {
        let covered = self.some_glyphs(2);
        let coverage = self.coverage(&covered);
        let mut out = Builder::new(&[1]);
        out.offset(coverage);
        // Now and then an index past the array.
        let missing = usize::from(self.rng.one_in(8));
        out.list(covered.iter().skip(missing).map(|_| set(self)).collect());
        out.build()
    }

    fn glyph_list(&mut self, count: usize) -> Vec<u8> {
        let mut out = vec![count as u16];
        out.extend((0..count).map(|_| self.glyph()));
        words(&out)
    }

    fn substitution(&mut self, kind: u16) -> Vec<u8> {
        match kind {
            1 => {
                let covered = self.some_glyphs(2);
                let coverage = self.coverage(&covered);
                if self.rng.one_in(3) {
                    let mut out = Builder::new(&[1]);
                    out.offset(coverage);
                    out.values(&[self.rng.pick(&[1, 2, 0xFFFF, 0xFFFE])]);
                    return out.build();
                }
                let mut out = Builder::new(&[2]);
                out.offset(coverage);
                out.values(&[covered.len() as u16]);
                for _ in covered {
                    let glyph = self.glyph();
                    out.values(&[glyph]);
                }
                out.build()
            }
            2 => self.sets(|m| {
                let count = m.rng.pick(&[0, 1, 2, 2, 3, 9]);
                m.glyph_list(count)
            }),
            3 => self.sets(|m| {
                let count = m.rng.below(5);
                m.glyph_list(count)
            }),
            4 => self.sets(|m| {
                let ligatures = (0..1 + m.rng.below(3))
                    .map(|_| {
                        let count = m.rng.pick(&[0, 1, 2, 2, 2, 3, 3, 4]);
                        let mut out = vec![m.glyph(), count as u16];
                        for _ in 1..count {
                            out.push(m.glyph());
                        }
                        words(&out)
                    })
                    .collect();
                let mut out = Builder::default();
                out.list(ligatures);
                out.build()
            }),
            _ => {
                let covered = self.some_glyphs(2);
                let coverage = self.coverage(&covered);
                let mut out = Builder::new(&[1]);
                out.offset(coverage);
                for _ in 0..2 {
                    let coverages = (0..self.rng.below(3))
                        .map(|_| self.some_coverage())
                        .collect();
                    out.list(coverages);
                }
                out.values(&[covered.len() as u16]);
                for _ in covered {
                    let glyph = self.glyph();
                    out.values(&[glyph]);
                }
                out.build()
            }
        }
    }

    fn design(&mut self) -> u16 {
        self.rng
            .pick(&[0, 1, 25, 90, 611, 0x7FFF, 0x8000, 0xFFFF, 0xFFA6])
    }

    fn device(&mut self) -> Vec<u8> {
        let start = self.rng.below(12) as u16;
        let format = self.rng.pick(&[1, 2, 3, 3, 0x8000]);
        let mut out = vec![start, start + 30, format];
        out.extend((0..16).map(|_| self.rng.next() as u16));
        words(&out)
    }

    fn anchor(&mut self) -> Option<Vec<u8>> {
        if self.rng.one_in(10) {
            return None;
        }
        let format = self.rng.pick(&[1, 1, 2, 3, 3, 4]);
        let mut out = Builder::new(&[format]);
        for _ in 0..2 {
            let value = self.design();
            out.values(&[value]);
        }
        if format == 2 {
            out.values(&[1]);
        }
        if format == 3 {
            for _ in 0..2 {
                let device = (!self.rng.one_in(3)).then(|| self.device());
                out.optional(device);
            }
        }
        Some(out.build())
    }

    fn value_format(&mut self) -> u16 {
        self.rng
            .pick(&[0, 1, 4, 4, 5, 0x0F, 0x44, 0x37, 0x7F, 0xFF])
    }

    /// Device offsets are small numbers here, so they lead to some bytes of the same table.
    fn value_record(&mut self, format: u16) -> Vec<u16> {
        (0..8)
            .filter(|bit| format >> bit & 1 != 0)
            .map(|bit| match bit {
                0..=3 => self.design(),
                _ => 2 * self.rng.below(60) as u16,
            })
            .collect()
    }

    /// An array with the count of its rows and `columns` anchors in each.
    fn anchors(&mut self, rows: usize, columns: usize) -> Vec<u8> {
        let mut out = Builder::new(&[rows as u16]);
        for _ in 0..rows * columns {
            let anchor = self.anchor();
            out.optional(anchor);
        }
        out.build()
    }

    fn positioning(&mut self, kind: u16) -> Vec<u8> {
        let covered = self.some_glyphs(2);
        let coverage = self.coverage(&covered);
        let classes = 1 + self.rng.below(3);
        let format = match kind {
            1 | 2 => 1 + self.rng.below(2) as u16,
            _ => 1,
        };
        let mut out = Builder::new(&[format]);
        out.offset(coverage);
        match (kind, format) {
            (1, 1) => {
                let value_format = self.value_format();
                out.values(&[value_format]);
                out.values(&self.value_record(value_format));
            }
            (1, _) => {
                let value_format = self.value_format();
                out.values(&[value_format, covered.len() as u16]);
                for _ in covered {
                    out.values(&self.value_record(value_format));
                }
            }
            (2, _) => {
                let formats = [self.value_format(), self.value_format()];
                out.values(&formats);
                if format == 1 {
                    let pairs = |m: &mut Self| {
                        let seconds = m.some_glyphs(2);
                        let mut out = vec![seconds.len() as u16];
                        for second in seconds {
                            out.push(second);
                            out.extend(m.value_record(formats[0]));
                            out.extend(m.value_record(formats[1]));
                        }
                        words(&out)
                    };
                    out.list(covered.iter().map(|_| pairs(self)).collect());
                } else {
                    for _ in 0..2 {
                        let class_def = self.class_def(classes + 1);
                        out.offset(class_def);
                    }
                    out.values(&[classes as u16; 2]);
                    for _ in 0..classes * classes {
                        out.values(&self.value_record(formats[0]));
                        out.values(&self.value_record(formats[1]));
                    }
                }
            }
            (3, _) => {
                out.values(&[covered.len() as u16]);
                for _ in 0..2 * covered.len() {
                    let anchor = self.anchor();
                    out.optional(anchor);
                }
            }
            _ => {
                let bases = self.some_glyphs(2);
                let base_coverage = self.coverage(&bases);
                out.offset(base_coverage);
                out.values(&[classes as u16]);
                let mut marks = Builder::new(&[covered.len() as u16]);
                for _ in covered {
                    marks.values(&[self.rng.below(classes) as u16]);
                    let anchor = self.anchor();
                    marks.optional(anchor);
                }
                out.offset(marks.build());
                let base_array = if kind == 5 {
                    let ligatures = bases
                        .iter()
                        .map(|_| {
                            let components = self.rng.below(4);
                            self.anchors(components, classes)
                        })
                        .collect();
                    let mut out = Builder::default();
                    out.list(ligatures);
                    out.build()
                } else {
                    self.anchors(bases.len(), classes)
                };
                out.offset(base_array);
            }
        }
        out.build()
    }

    fn lookup(&mut self, gpos: bool, context_share: usize) -> Vec<u8> {
        let (context, chain, extension) = if gpos { (7, 8, 9) } else { (5, 6, 7) };
        let last = self.after.is_some_and(|i| i + 1 >= self.lookups);
        let kind = if !last && self.rng.below(100) < context_share {
            self.rng.pick(&[context, chain, chain])
        } else if gpos {
            self.rng.pick(&[1, 1, 2, 2, 3, 4, 5, 6])
        } else {
            self.rng.pick(&[1, 2, 2, 3, 4, 4, 8])
        };
        let subtables: Vec<_> = (0..1 + self.rng.below(2))
            .map(|_| match kind {
                _ if kind == context => self.context(false),
                _ if kind == chain => self.context(true),
                _ if gpos => self.positioning(kind),
                _ => self.substitution(kind),
            })
            .collect();
        let flag = self
            .rng
            .pick(&[0, 0, 0, 1, 2, 4, 8, 0x0100, 0x0200, 0x0010]);
        let extended = self.rng.one_in(5);
        let mut out = Builder::new(&[if extended { extension } else { kind }, flag]);
        out.list(if extended {
            let wrap = |subtable| [words(&[1, kind, 0, 8]), subtable].concat();
            subtables.into_iter().map(wrap).collect()
        } else {
            subtables
        });
        if flag == 0x0010 {
            out.values(&[self.rng.below(3) as u16]); // the mark filtering set
        }
        out.build()
    }

    /// A GSUB or GPOS table for the script dev2. `None` when it is over 64 KB.
    fn layout(&mut self, features: &[&[u8; 4]], loops: bool) -> Option<Vec<u8>> {
        self.lookups = 6 + self.rng.below(11);
        let context_share = self.rng.pick(&[40, 60, 80, 90]);
        let gpos = features.contains(&b"kern");
        let lookups: Vec<_> = (0..self.lookups)
            .map(|i| {
                self.after = (!loops).then_some(i);
                self.lookup(gpos, context_share)
            })
            .collect();
        if lookups.iter().map(Vec::len).sum::<usize>() > 60_000 {
            return None;
        }
        let mut lookup_list = Builder::default();
        lookup_list.list(lookups);

        let mut feature_list = Builder::new(&[features.len() as u16]);
        for feature in features {
            let mut chosen: Vec<_> = (0..1 + self.rng.below(5))
                .map(|_| self.rng.below(self.lookups) as u16)
                .collect();
            chosen.sort();
            chosen.dedup();
            let mut table = vec![0, chosen.len() as u16];
            table.extend(chosen);
            let [a, b, c, d] = **feature;
            feature_list.values(&[u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]);
            feature_list.offset(words(&table));
        }
        let mut language = vec![0, 0xFFFF, features.len() as u16];
        language.extend(0..features.len() as u16);
        let mut script = Builder::default();
        script.offset(words(&language));
        script.values(&[0]);
        let mut script_list = Builder::new(&[1]);
        script_list.values(&[u16::from_be_bytes(*b"de"), u16::from_be_bytes(*b"v2")]);
        script_list.offset(script.build());

        let mut out = Builder::new(&[1, 0]);
        out.offset(script_list.build());
        out.offset(feature_list.build());
        out.offset(lookup_list.build());
        Some(out.build())
    }

    fn gdef(&mut self) -> Vec<u8> {
        let mut out = Builder::new(&[1, 2]);
        let classes = self.class_def(4);
        out.offset(classes);
        out.values(&[0, 0]);
        let mark_classes = self.class_def(3);
        out.offset(mark_classes);
        // Two mark glyph sets, with 32-bit offsets.
        let sets = [self.some_coverage(), self.some_coverage()];
        let second = 12 + sets[0].len() as u16;
        out.offset([words(&[1, 2, 0, 12, 0, second]), sets.concat()].concat());
        out.build()
    }
}

/// `None` when the lookups do not fit the 16-bit offsets. With `loops`, lookups may nest
/// themselves without end.
pub fn random_font(rng: &mut Rng, loops: bool) -> Option<Vec<u8>> {
    let mut glyphs: Vec<u16> = Vec::new();
    while glyphs.len() < 8 {
        // Glyphs 1 to 128 are the Devanagari block; these are its letters and signs.
        let glyph = 1 + rng.below(0x60) as u16;
        if !glyphs.contains(&glyph) {
            glyphs.push(glyph);
        }
    }
    glyphs.sort();
    let mut maker = Maker {
        rng,
        glyphs,
        lookups: 0,
        after: None,
    };
    let gsub = maker.layout(
        &[
            b"abvs", b"akhn", b"blwf", b"blws", b"calt", b"ccmp", b"half", b"pref", b"pres",
            b"pstf", b"rand", b"rphf", b"vatu",
        ],
        loops,
    )?;
    let gpos = maker.layout(&[b"abvm", b"blwm", b"dist", b"kern", b"mark"], loops)?;

    let gdef = (!maker.rng.one_in(3)).then(|| maker.gdef());
    Some(font(gdef, gsub, gpos))
}

/// A font whose GSUB lookup 0 matches `input` glyphs 1, makes `copies` of the one at `grown` with
/// lookup 1, then changes the one at sequence position `changed` with lookup 2.
pub fn long_rule_font(input: u16, grown: u16, copies: u16, changed: u16) -> Vec<u8> {
    let coverage = || words(&[1, 1, 1]);
    let mut rule = Builder::new(&[3, input, 2]);
    for _ in 0..input {
        rule.offset(coverage());
    }
    rule.values(&[grown, 1, changed, 2]);
    let mut multiple = Builder::new(&[1]);
    multiple.offset(coverage());
    let mut sequence = vec![copies];
    sequence.extend((0..copies).map(|_| 1));
    multiple.list(vec![words(&sequence)]);
    let mut single = Builder::new(&[2]);
    single.offset(coverage());
    single.values(&[1, 2]);

    let mut lookups = Builder::default();
    lookups.list(
        [(5, rule), (2, multiple), (1, single)]
            .into_iter()
            .map(|(kind, subtable)| {
                let mut lookup = Builder::new(&[kind, 0]);
                lookup.list(vec![subtable.build()]);
                lookup.build()
            })
            .collect(),
    );
    let mut gsub = Builder::new(&[1, 0, 0, 0]);
    gsub.offset(lookups.build());
    font(None, gsub.build(), Vec::new())
}

fn font(gdef: Option<Vec<u8>>, gsub: Vec<u8>, gpos: Vec<u8>) -> Vec<u8> {
    let mut head = vec![0; 27];
    head[9] = 1000; // units per em
    let mut hhea = vec![0; 18];
    hhea[17] = GLYPHS;
    let hmtx: Vec<u16> = (0..GLYPHS).flat_map(|glyph| [200 + 5 * glyph, 0]).collect();
    let cmap = [
        0,
        1,
        3,
        10,
        0,
        12,
        12,
        0,
        0,
        16 + 12 * 2,
        0,
        0,
        0,
        2,
        0,
        0x900,
        0,
        0x97F,
        0,
        1,
        0,
        0x25CC,
        0,
        0x25CC,
        0,
        130,
    ];
    let mut tables = vec![
        (*b"GPOS", gpos),
        (*b"GSUB", gsub),
        (*b"cmap", words(&cmap)),
        (*b"head", words(&head)),
        (*b"hhea", words(&hhea)),
        (*b"hmtx", words(&hmtx)),
        (*b"maxp", words(&[0, 0x5000, GLYPHS])),
    ];
    if let Some(gdef) = gdef {
        tables.insert(0, (*b"GDEF", gdef));
    }
    let mut font = words(&[1, 0, tables.len() as u16, 0, 0, 0]);
    let mut at = font.len() + 16 * tables.len();
    let mut data = Vec::new();
    for (tag, table) in tables {
        font.extend(tag);
        for value in [0, at as u32, table.len() as u32] {
            font.extend(value.to_be_bytes());
        }
        at += table.len();
        data.extend(table);
    }
    font.extend(data);
    font
}
