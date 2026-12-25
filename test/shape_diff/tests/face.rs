//! `Face`, `Scale` and the lookup filters against C++: project fonts, damaged copies of them,
//! and made-up cmap tables of every format.

use shape_diff::{
    all_fonts, damage, head_and_maxp, layout_fonts, pack, random_layout, sfnt, without_tables,
    words, CxxFace, CxxFaceData, Field, RawTable, Rng,
};
use xp_shape::{
    digest::Digest,
    face::{lookup_props, subtable, subtable_count, Face, FaceTables, Scale},
    list::List,
    lookup_type::{resolve_extension, Gsub, LayoutTable, LAYOUT_TABLES},
    plan::filters::{append_subtable_digests, lookup_digest},
};

#[repr(C)]
#[derive(Debug)]
struct FaceValues {
    layout: [RawTable; 2],
    compiled_plans: RawTable,
    glyph_count: u32,
    upem: u16,
    lookup_count: [u16; 2],
    has_glyph_classes: bool,
    has_filters: [bool; 2],
}

extern "C" {
    fn ot_face_values(face: *const CxxFaceData, out: *mut FaceValues);
    fn ot_face_nominal_glyph(face: *const CxxFaceData, cp: u32, glyph: *mut u32) -> bool;
    fn ot_face_advance(face: *const CxxFaceData, glyph: u32) -> i32;
    fn ot_face_glyph_props(face: *const CxxFaceData, glyph: u32) -> u16;
    fn ot_face_mark_set_covers(face: *const CxxFaceData, set: u32, glyph: u32) -> bool;
    fn ot_face_sanitize_lookup_props(face: *const CxxFaceData, props: u32) -> u32;
    fn ot_face_lookup(
        face: *const CxxFaceData,
        table: i32,
        index: u32,
        lookup: *mut RawTable,
        props: *mut u32,
        subtables: *mut u16,
    );
    fn ot_scale_new(scale: i32, ppem: u32, upem: u16, out: *mut Scale);
    fn ot_scale_em(scale: *const Scale, v: i32, fscale: *mut f32) -> i32;
    fn ot_resolve_extension(table: i32, kind: *mut u16, subtable: *mut RawTable);
    fn ot_lookup_digest(face: *const CxxFaceData, table: i32, index: u32, out: *mut Digest);
    fn ot_subtable_digests(
        face: *const CxxFaceData,
        table: i32,
        index: u32,
        out: *mut u8,
        room: usize,
    ) -> usize;
}

/// Both faces of a font, or `None` when both refuse it.
fn faces<'a>(font: &'a [u8], what: &str) -> Option<(Face<'a>, CxxFace<'a>)> {
    let rust = FaceTables::from_sfnt(font).and_then(|tables| Face::new(&tables));
    let cxx = CxxFace::new(font);
    assert_eq!(rust.is_some(), cxx.is_some(), "{what}");
    rust.zip(cxx)
}

fn compare_values(face: &Face, cxx: &CxxFace, what: &str) {
    let mut v = FaceValues {
        layout: [RawTable::NONE; 2],
        compiled_plans: RawTable::NONE,
        glyph_count: 0,
        upem: 0,
        lookup_count: [0; 2],
        has_glyph_classes: false,
        has_filters: [false; 2],
    };
    unsafe { ot_face_values(cxx.as_ptr(), &mut v) }
    assert_eq!(face.glyph_count(), v.glyph_count, "{what}");
    assert_eq!(face.upem(), v.upem, "{what}");
    assert_eq!(face.has_glyph_classes(), v.has_glyph_classes, "{what}");
    assert!(v.compiled_plans.is(face.compiled_plans()), "{what}");
    for t in LAYOUT_TABLES {
        assert!(v.layout[t as usize].is(face.layout(t)), "{what}");
        assert_eq!(face.lookup_count(t), v.lookup_count[t as usize], "{what}");
        assert_eq!(
            face.filters(t).is_some(),
            v.has_filters[t as usize],
            "{what}: filters of {t:?}"
        );
    }
}

fn compare_codepoint(face: &Face, cxx: &CxxFace, cp: u32, what: &str) -> bool {
    let mut glyph = 0;
    let mapped = unsafe { ot_face_nominal_glyph(cxx.as_ptr(), cp, &mut glyph) };
    let rust = face.nominal_glyph(cp);
    assert_eq!(rust, mapped.then_some(glyph), "{what}: U+{cp:04X}");
    mapped
}

fn compare_glyph(face: &Face, cxx: &CxxFace, glyph: u32, what: &str) {
    let c = cxx.as_ptr();
    unsafe {
        assert_eq!(
            face.advance(glyph),
            ot_face_advance(c, glyph),
            "{what}: {glyph}"
        );
        assert_eq!(
            face.glyph_props(glyph),
            ot_face_glyph_props(c, glyph),
            "{what}: {glyph}"
        );
        for set in [0, 1, 2, 5, 0xFFFF] {
            assert_eq!(
                face.mark_set_covers(set, glyph),
                ot_face_mark_set_covers(c, set, glyph),
                "{what}: {glyph} in {set}"
            );
        }
    }
}

fn compare_lookup(face: &Face, cxx: &CxxFace, t: LayoutTable, index: u32, what: &str) {
    let c = cxx.as_ptr();
    let table = t as i32;
    let rust = face.lookup(t, index);
    let (mut lookup, mut props, mut count) = (RawTable::NONE, 0, 0);
    unsafe { ot_face_lookup(c, table, index, &mut lookup, &mut props, &mut count) }
    assert!(lookup.is(rust), "{what}: {t:?} lookup {index}");
    assert_eq!(lookup_props(rust), props, "{what}: {t:?} lookup {index}");
    assert_eq!(subtable_count(rust), count, "{what}: {t:?} lookup {index}");
    for i in 0..count.min(20) {
        let st = subtable(rust, i);
        let mut kind = rust.u16(0);
        let mut resolved = RawTable {
            data: st.data().as_ptr(),
            length: st.len(),
        };
        let (rust_kind, rust_table) = resolve_extension(t, kind, st);
        unsafe { ot_resolve_extension(table, &mut kind, &mut resolved) }
        assert!(resolved.is(rust_table), "{what}: {t:?} lookup {index}, {i}");
        // C++ keeps the type of an Extension it cannot resolve; nothing reads it then.
        if !rust_table.is_empty() {
            assert_eq!(rust_kind, kind);
        }
    }
    if index > 0xFFFF {
        return;
    }
    let mut digest = Digest::default();
    unsafe { ot_lookup_digest(c, table, index, &mut digest) }
    assert_eq!(lookup_digest(face, t, index as u16), digest, "{what}");
    if count > 2_000 {
        return;
    }
    let mut cxx_digests = vec![0; usize::from(count) * 24];
    let size = unsafe {
        ot_subtable_digests(c, table, index, cxx_digests.as_mut_ptr(), cxx_digests.len())
    };
    let mut digests = List::new();
    assert!(digests.reserve(size));
    assert!(append_subtable_digests(face, t, index as u16, &mut digests));
    assert_eq!(digests[..], cxx_digests, "{what}: {t:?} lookup {index}");
}

fn compare_props(face: &Face, cxx: &CxxFace, rng: &Rng) {
    let props = rng.next() as u32 & rng.pick(&[!0, 0x3_FFFF, 0xFFFF]);
    assert_eq!(face.sanitize_lookup_props(props), unsafe {
        ot_face_sanitize_lookup_props(cxx.as_ptr(), props)
    });
}

#[test]
fn project_fonts_match() {
    let rng = Rng::new(20);
    for font in all_fonts() {
        let what = &font.name;
        let (face, cxx) = faces(&font.bytes, what).expect(what);
        compare_values(&face, &cxx, what);
        let mapped = (0..0x3100u32)
            .chain(0xFB00..0x1_0100)
            .chain((0..2_000).map(|_| rng.next() as u32))
            .filter(|&cp| compare_codepoint(&face, &cxx, cp, what))
            .count();
        assert!(mapped > 50 || what == "Nested.layout", "{what}: {mapped}");
        for glyph in (0..face.glyph_count() + 20).chain([0xFFFF, 0x10000, u32::MAX]) {
            compare_glyph(&face, &cxx, glyph, what);
        }
        for t in LAYOUT_TABLES {
            for index in (0..u32::from(face.lookup_count(t)) + 3).chain([0xFFFF, 0x10000]) {
                compare_lookup(&face, &cxx, t, index, what);
            }
        }
        for _ in 0..200 {
            compare_props(&face, &cxx, &rng);
        }
    }
}

#[test]
fn damaged_fonts_match() {
    let rng = Rng::new(21);
    let fonts = layout_fonts();
    let mut refused_filters = 0;
    for run in 0..6_000 {
        let source = &fonts[run % fonts.len()];
        let what = &format!("run {run}, {}", source.name);
        let mut font = source.bytes.clone();
        damage(
            &mut font,
            &rng,
            &[
                b"head", b"maxp", b"hhea", b"cmap", b"cmap", b"GDEF", b"GDEF", b"GSUB", b"GPOS",
                b"CPac",
            ],
        );
        match rng.below(12) {
            // The table directory, or the end of the file.
            0 => {
                let at = 4 + rng.below(12 * 16);
                font[at] = rng.next() as u8;
            }
            1 => font.truncate(rng.below(font.len())),
            2 => font = without_tables(&font, &[rng.pick(&[b"hmtx", b"head", b"cmap", b"GDEF"])]),
            _ => {}
        }
        let Some((face, cxx)) = faces(&font, what) else {
            continue;
        };
        compare_values(&face, &cxx, what);
        refused_filters += u32::from(face.filters(Gsub).is_none());
        for _ in 0..40 {
            let block = rng.pick(&[0, 0x900, 0x980, 0xB80, 0xD80, 0x2000]);
            compare_codepoint(&face, &cxx, block + rng.below(0x100) as u32, what);
            let glyph = rng.pick(&[rng.below(1_000) as u32, rng.next() as u32]);
            compare_glyph(&face, &cxx, glyph, what);
            compare_props(&face, &cxx, &rng);
        }
        for t in LAYOUT_TABLES {
            for _ in 0..6 {
                let count = usize::from(face.lookup_count(t));
                compare_lookup(&face, &cxx, t, rng.below(count + 2) as u32, what);
            }
        }
    }
    assert!((100..5_900).contains(&refused_filters), "{refused_filters}");
}

/// Made-up lookups: every type in both tables, and Extension lookups that mix types, wrap
/// another Extension or have a wrong format.
#[test]
fn random_lookups_match() {
    let rng = Rng::new(24);
    let mut dropped = 0;
    for run in 0..20_000 {
        let what = &format!("run {run}");
        let [head, maxp] = head_and_maxp(1000, 500);
        let font = sfnt(&[
            head,
            maxp,
            (b"cmap", vec![0; 4]),
            (b"GSUB", random_layout(&rng)),
            (b"GPOS", random_layout(&rng)),
        ]);
        let (face, cxx) = faces(&font, what).expect(what);
        for t in LAYOUT_TABLES {
            for index in 0..u32::from(face.lookup_count(t)) {
                compare_lookup(&face, &cxx, t, index, what);
                dropped += u32::from(face.lookup(t, index).is_empty());
            }
        }
    }
    assert!(dropped > 1_000, "{dropped}");
}

/// A cmap subtable that maps some codepoints near `base`, in one of the formats.
fn cmap_subtable(rng: &Rng, format: u16, base: u32) -> Vec<u8> {
    let count = rng.below(6);
    let lie = |rng: &Rng, v: u32| {
        if rng.one_in(8) {
            // Not 0x8000_0000 groups: see `a_cmap_with_2_31_groups_maps_nothing`.
            rng.pick(&[0, 1, v + 1, 0xFFFF, 0x7FFF_FFFF, 0x8000_0001, u32::MAX])
        } else {
            v
        }
    };
    match format {
        0 => {
            let mut out = words(&[0, 262, 0]);
            out.extend((0..rng.pick(&[256, 256, 60])).map(|_| rng.below(3) as u8 * 77));
            out
        }
        4 => {
            let mut at = base as u16;
            let mut starts = Vec::new();
            let mut ends = Vec::new();
            for _ in 0..count {
                at = at.wrapping_add(rng.below(6) as u16);
                starts.push(at);
                at = at.wrapping_add(rng.below(8) as u16);
                ends.push(at);
                at = at.wrapping_add(1);
            }
            starts.push(0xFFFF);
            ends.push(0xFFFF);
            let segments = starts.len();
            let ids: Vec<u16> = (0..rng.below(30)).map(|_| rng.below(400) as u16).collect();
            let deltas: Vec<u16> = starts
                .iter()
                .map(|&start| rng.pick(&[1, 0, 0u16.wrapping_sub(start), rng.next() as u16]))
                .collect();
            let offsets: Vec<u16> = (0..segments)
                .map(|i| {
                    let into = 2 * (segments - i + rng.below(ids.len() + 2)) as u16;
                    rng.pick(&[0, into, into, 0xFFFF])
                })
                .collect();
            let length = 16 + 8 * segments + 2 * ids.len();
            let length = lie(rng, length as u32) as u16;
            let doubled = lie(rng, 2 * segments as u32) as u16;
            let mut out = vec![4, length, 0, doubled, 0, 0, 0];
            out.extend(ends);
            out.push(0);
            for part in [starts, deltas, offsets, ids] {
                out.extend(part);
            }
            words(&out)
        }
        6 => {
            let ids: Vec<u16> = (0..rng.below(40)).map(|_| rng.below(30) as u16).collect();
            let mut out = vec![6, 0, 0, base as u16, lie(rng, ids.len() as u32) as u16];
            out.extend(ids);
            words(&out)
        }
        _ => {
            let mut fields = vec![
                Field::U16(format),
                Field::U16(0),
                Field::U32(0),
                Field::U32(0),
                Field::U32(lie(rng, count as u32)),
            ];
            let mut at = base;
            for _ in 0..count {
                let start = at + rng.below(6) as u32;
                at = start + rng.below(8) as u32;
                let glyph = rng.pick(&[rng.below(300) as u32, 0, u32::MAX - 2]);
                fields.extend([Field::U32(start), Field::U32(at), Field::U32(glyph)]);
                at += 1;
            }
            // Out of order now and then.
            if count > 1 && rng.one_in(6) {
                fields.swap(5, 8);
            }
            pack(&fields, &[])
        }
    }
}

#[test]
fn every_cmap_format_matches() {
    const KINDS: [(u16, u16); 10] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (0, 5),
        (0, 6),
        (1, 0),
        (3, 1),
        (3, 10),
    ];
    let rng = Rng::new(22);
    let mut mapped = [0u32; 14];
    for run in 0..30_000 {
        let base = rng.pick(&[0u32, 0x900, 0xFFE0]);
        let formats: Vec<u16> = (0..1 + rng.below(2))
            .map(|_| rng.pick(&[0, 4, 4, 4, 6, 12, 12, 13, 2]))
            .collect();
        let subtables: Vec<_> = formats
            .iter()
            .map(|&format| cmap_subtable(&rng, format, base))
            .collect();
        let mut kinds: Vec<_> = formats.iter().map(|_| rng.pick(&KINDS)).collect();
        kinds.sort();
        let mut fields = vec![Field::U16(0), Field::U16(formats.len() as u16)];
        for (i, (platform, encoding)) in kinds.iter().enumerate() {
            fields.extend([
                Field::U16(*platform),
                Field::U16(*encoding),
                Field::Offset32(i),
            ]);
        }
        let [head, maxp] = head_and_maxp(rng.pick(&[0, 15, 16, 1000, 16384, 16385]), 300);
        let font = sfnt(&[head, maxp, (b"cmap", pack(&fields, &subtables))]);
        let what = &format!("run {run}, formats {formats:?}");
        let (face, cxx) = faces(&font, what).expect(what);
        compare_values(&face, &cxx, what);
        for _ in 0..60 {
            let cp = rng.pick(&[
                base + rng.below(60) as u32,
                rng.below(300) as u32,
                rng.next() as u32,
            ]);
            if compare_codepoint(&face, &cxx, cp, what) && formats.len() == 1 {
                mapped[usize::from(formats[0])] += 1;
            }
        }
    }
    for format in [0, 4, 6, 12, 13] {
        assert!(mapped[format] > 2_000, "format {format}: {mapped:?}");
    }
}

/// `INT_MIN - 1` in C++ is undefined for exactly this count, and the search may never end.
/// The port finds nothing, as for every larger count.
#[test]
fn a_cmap_with_2_31_groups_maps_nothing() {
    let group = [0x8000_0000u32, 5, 9, 1];
    let mut fields = vec![Field::U16(12), Field::U16(0), Field::U32(0), Field::U32(0)];
    fields.extend(group.map(Field::U32));
    let cmap = pack(
        &[
            Field::U16(0),
            Field::U16(1),
            Field::U16(3),
            Field::U16(10),
            Field::Offset32(0),
        ],
        &[pack(&fields, &[])],
    );
    let [head, maxp] = head_and_maxp(1000, 10);
    let font = sfnt(&[head, maxp, (b"cmap", cmap)]);
    let face = Face::new(&FaceTables::from_sfnt(&font).unwrap()).unwrap();
    assert_eq!(face.nominal_glyph(6), None);
}

#[test]
fn scales_match() {
    let rng = Rng::new(23);
    for _ in 0..50_000 {
        let scale = rng.pick(&[2133, 1024, -900, rng.next() as i32]);
        let upem = 16 + rng.below(16384 - 15) as u16;
        let ppem = rng.below(200) as u32;
        let rust = Scale::new(scale, ppem, upem);
        let mut cxx = Scale::default();
        unsafe { ot_scale_new(scale, ppem, upem, &mut cxx) }
        assert_eq!(rust, cxx);
        for _ in 0..4 {
            // Font units are 16-bit; sums of a few of them reach the shaper.
            // With 20 bits the 64-bit product of the reference never overflows.
            let v = rng.next() as i32 >> rng.pick(&[12, 16, 20]);
            let mut fscale = 0.0;
            let em = unsafe { ot_scale_em(&cxx, v, &mut fscale) };
            assert_eq!((rust.em_scale_x(v), rust.em_scale_y(v)), (em, em));
            assert_eq!(rust.em_fscale_x(v).to_bits(), fscale.to_bits());
            assert_eq!(rust.em_fscale_y(v).to_bits(), fscale.to_bits());
        }
    }
}

#[test]
fn a_font_without_tables_is_refused() {
    for font in [&[][..], &[0; 11], &[0; 12]] {
        assert!(faces(font, "short").is_none());
    }
}
