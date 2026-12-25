//! The shared types against C++: layouts, buffer operations, digests.

use shape_diff::{cxx_layouts, CxxBuffer, CxxBufferData, Rng, Snapshot};
use std::mem::{offset_of, size_of};
use xp_shape::{
    buffer::{Buffer, GlyphInfo, GlyphPosition, MAX_CONTEXT_LENGTH, MAX_NESTING_LEVEL},
    digest::{read_digest, record_may_have, Digest},
    face::Scale,
};

extern "C" {
    fn ot_buffer_prepare(b: *mut CxxBufferData, max_glyphs: u32) -> bool;
    fn ot_buffer_allocate_lig_id(b: *mut CxxBufferData) -> u8;
    fn ot_buffer_can_grow(b: *mut CxxBufferData, extra: u32) -> bool;
    fn ot_buffer_remove_glyph(b: *mut CxxBufferData, i: u32);
    fn ot_buffer_move_glyph(b: *mut CxxBufferData, from: u32, to: u32);
    fn ot_buffer_reverse_range(b: *mut CxxBufferData, start: u32, end: u32);
    fn ot_buffer_refresh_digest(b: *mut CxxBufferData);
    fn ot_digest_add(d: *mut Digest, glyph: u32);
    fn ot_digest_add_range(d: *mut Digest, a: u32, b: u32);
    fn ot_digest_may_have(d: *const Digest, glyph: u32) -> bool;
    fn ot_digest_may_intersect(a: *const Digest, b: *const Digest) -> bool;
    fn ot_digest_record_may_have(record: *const u8, glyph: u32) -> bool;
    fn ot_glyph_info_values(g: *const GlyphInfo, out: *mut u32) -> usize;
    fn ot_glyph_info_set_lig(g: *mut GlyphInfo, ligature: bool, id: u32, n: u32);
    fn ot_pack_syllable(serial: u32, kind: u32) -> u8;
}

#[test]
fn shared_types_have_the_same_layout() {
    let rust = [
        size_of::<GlyphInfo>(),
        offset_of!(GlyphInfo, codepoint),
        offset_of!(GlyphInfo, mask),
        offset_of!(GlyphInfo, glyph_index),
        offset_of!(GlyphInfo, glyph_props),
        offset_of!(GlyphInfo, unicode_props),
        offset_of!(GlyphInfo, lig_props),
        offset_of!(GlyphInfo, syllable),
        offset_of!(GlyphInfo, category),
        offset_of!(GlyphInfo, position),
        size_of::<GlyphPosition>(),
        offset_of!(GlyphPosition, x_advance),
        offset_of!(GlyphPosition, y_advance),
        offset_of!(GlyphPosition, x_offset),
        offset_of!(GlyphPosition, y_offset),
        offset_of!(GlyphPosition, attach_chain),
        offset_of!(GlyphPosition, attach_type),
        size_of::<Digest>(),
        size_of::<Scale>(),
        offset_of!(Scale, x_mult),
        offset_of!(Scale, y_mult),
        offset_of!(Scale, x_multf),
        offset_of!(Scale, y_multf),
        offset_of!(Scale, x_ppem),
        offset_of!(Scale, y_ppem),
        MAX_NESTING_LEVEL,
        MAX_CONTEXT_LENGTH,
    ];
    assert_eq!(rust.map(|v| v as u32).to_vec(), cxx_layouts());
}

fn random_glyph(rng: &mut Rng) -> GlyphInfo {
    let random = rng.next();
    GlyphInfo {
        codepoint: rng.below(70_000) as u32,
        mask: random as u32,
        glyph_index: (random >> 32) as u16,
        glyph_props: (random >> 40) as u16,
        unicode_props: (random >> 48) as u16,
        lig_props: rng.next() as u8,
        syllable: rng.next() as u8,
        category: rng.next() as u8,
        position: rng.next() as u8,
    }
}

#[test]
fn buffer_operations_match() {
    let mut rng = Rng(1);
    let mut rust = Buffer::new();
    let mut cxx = CxxBuffer::new();
    Snapshot::from(&rust).assert_same(&cxx.snapshot(), "new buffer");
    for run in 0..2_000 {
        let max = rng.below(80);
        assert!(rust.prepare(max) && unsafe { ot_buffer_prepare(cxx.as_ptr(), max as u32) });
        Snapshot::from(&rust).assert_same(&cxx.snapshot(), format!("run {run}, prepared"));
        for _ in 0..rng.below(max + 1) {
            assert!(rust.info.push(random_glyph(&mut rng)));
        }
        rust.serial = rng.next() as u8;
        rust.idx = rng.below(rust.len() + 1);
        cxx.set(&Snapshot::from(&rust));
        for step in 0..12 {
            let len = rust.len();
            let c = cxx.as_ptr();
            let operation = rng.below(6);
            match operation {
                0 if len > 0 => {
                    let i = rng.below(len);
                    rust.remove_glyph(i);
                    unsafe { ot_buffer_remove_glyph(c, i as u32) }
                }
                1 if len > 0 => {
                    let (from, to) = (rng.below(len), rng.below(len));
                    rust.move_glyph(from, to);
                    unsafe { ot_buffer_move_glyph(c, from as u32, to as u32) }
                }
                2 => {
                    let end = rng.below(len + 1);
                    let start = rng.below(end + 1);
                    rust.reverse_range(start, end);
                    unsafe { ot_buffer_reverse_range(c, start as u32, end as u32) }
                }
                3 => {
                    let extra = rng.below(20);
                    let cxx_grows = unsafe { ot_buffer_can_grow(c, extra as u32) };
                    assert_eq!(rust.can_grow(extra), cxx_grows);
                }
                4 => {
                    let cxx_id = unsafe { ot_buffer_allocate_lig_id(c) };
                    assert_eq!(rust.allocate_lig_id(), cxx_id);
                }
                _ => {
                    rust.refresh_digest();
                    unsafe { ot_buffer_refresh_digest(c) }
                }
            }
            let what = format!("run {run}, step {step}, operation {operation}");
            Snapshot::from(&rust).assert_same(&cxx.snapshot(), what);
        }
    }
    // Positions are 16-bit: a longer run is refused.
    for (max, fits) in [(65_536, true), (65_537, false)] {
        assert_eq!(rust.prepare(max), fits);
        assert_eq!(unsafe { ot_buffer_prepare(cxx.as_ptr(), max as u32) }, fits);
    }
}

#[test]
fn a_full_list_refuses_more() {
    let mut rust = Buffer::new();
    assert!(rust.prepare(2));
    while rust.info.push(GlyphInfo::default()) {}
    assert_eq!(rust.len(), rust.info.capacity());
    assert!(!rust.can_grow(1) && !rust.successful);
}

#[test]
fn digests_match() {
    let mut rng = Rng(2);
    let mut others = [Digest::default(); 8];
    for run in 0..20_000 {
        let mut rust = Digest::default();
        for _ in 0..rng.below(6) {
            let span = rng.pick(&[64, 1 << 16, 1 << 32]);
            let (a, b) = (rng.below(span) as u32, rng.below(span) as u32);
            let mut cxx = rust;
            if rng.one_in(2) {
                rust.add(a);
                unsafe { ot_digest_add(&mut cxx, a) }
            } else {
                rust.add_range(a, b);
                unsafe { ot_digest_add_range(&mut cxx, a, b) }
            }
            assert_eq!(rust, cxx, "run {run}: {a} {b}");
        }
        let mut stored = vec![0xA5; 24];
        stored.extend(rust.to_bytes());
        assert_eq!(read_digest(&stored, 1), rust);
        for _ in 0..8 {
            let glyph = rng.below(70_000) as u32;
            let (cxx, record) = unsafe {
                (
                    ot_digest_may_have(&rust, glyph),
                    ot_digest_record_may_have(stored[24..].as_ptr(), glyph),
                )
            };
            assert_eq!(rust.may_have(glyph), cxx);
            assert_eq!(record_may_have(&stored, 1, glyph), record);
        }
        let other = &mut others[run % 8];
        let cxx = unsafe { ot_digest_may_intersect(&rust, other) };
        assert_eq!(rust.may_intersect(other), cxx);
        *other = rust;
    }
}

#[test]
fn glyph_values_match() {
    let mut rng = Rng(3);
    for _ in 0..100_000 {
        let mut g = random_glyph(&mut rng);
        // Few categories have rules of their own; make them common.
        if rng.one_in(2) {
            g.unicode_props = g.unicode_props & !0x1F | rng.pick(&[1, 9, 10, 11, 12, 13]);
        }
        let derived = [
            u32::from(g.gen_cat()),
            g.is_unicode_mark().into(),
            g.combining_class().into(),
            g.is_default_ignorable().into(),
            g.is_zwnj().into(),
            g.is_zwj().into(),
            g.is_hidden().into(),
            g.syllable_type().into(),
            g.is_base_glyph().into(),
            g.is_ligature().into(),
            g.is_mark().into(),
            g.substituted().into(),
            g.ligated().into(),
            g.multiplied().into(),
            g.lig_id().into(),
            g.ligated_and_didnt_multiply().into(),
            g.ligated_internal().into(),
            g.lig_comp(),
            g.lig_num_comps(),
            g.lig_num_comps_in_ligation(),
        ];
        let mut cxx = [0; 32];
        let count = unsafe { ot_glyph_info_values(&g, cxx.as_mut_ptr()) };
        assert_eq!(derived[..], cxx[..count], "{g:?}");

        let (id, n) = (rng.below(8) as u8, rng.below(70) as u32);
        for ligature in [false, true] {
            let mut c = g;
            unsafe { ot_glyph_info_set_lig(&mut c, ligature, id.into(), n) }
            if ligature {
                g.set_lig_props_for_ligature(id, n);
            } else {
                g.set_lig_props_for_mark(id, n);
            }
            assert_eq!(g, c);
        }
        let (serial, kind) = (rng.below(300) as u32, rng.below(16) as u8);
        assert_eq!(GlyphInfo::pack_syllable(serial, kind), unsafe {
            ot_pack_syllable(serial, kind.into())
        });
    }
}
