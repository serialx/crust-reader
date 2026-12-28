// SAFETY(unsafe_code): The host bindings borrow the linked font tables and keep the font owner alive through each lookup and draw.
#![feature(optimize_attribute)]
// Host bindings only. Instrumentation appends observers to copies of the real modules.
mod cache;
mod files_support {
    use xp_core::font::raw::FontData;
    pub struct Owner(pub *const FontData);
    impl Owner {
        pub unsafe fn data(o: *const Self, _: i32, _: u8) -> *const FontData {
            (*o).0
        }
        pub unsafe fn slot(o: *const Self, _: i32, _: u8) -> *const *const FontData {
            &(*o).0
        }
    }
    pub unsafe fn xp_font_lookup(data: *const FontData, cp: u32) -> *const core::ffi::c_void {
        xp_core::font::Font::new(&*data).glyph_with_pointer(cp).1
    }
    pub unsafe fn bitmap(
        _: *const Owner,
        f: *const FontData,
        p: *const core::ffi::c_void,
    ) -> xp_core::glyph::Bitmap {
        assert!((*f).groups.is_null());
        let g = (*f).decode(p);
        xp_core::glyph::Bitmap {
            data: (*f).bitmap.add(g.data_offset as usize),
            len: g.data_length.into(),
        }
    }
}
use files_support as font_registry;
use files_support as font_runtime;
use files_support as font;
mod stable_owner;
mod app {
    pub(crate) use super::stable_owner;
    pub(crate) mod status_preview {
        pub(crate) enum Draw {}
        impl Draw {
            pub(crate) fn requested(&self) -> bool {
                match *self {}
            }
            pub(crate) fn record(&mut self, _: &mut crate::ui_plan::Plan) -> bool {
                match *self {}
            }
        }
    }
}
mod gray;
mod placement;
mod status_glyphs;
mod stream;
mod streams;
mod ui_plan;
use placement::{Bitmap, PaintKind};
use std::{collections::HashMap, io::Cursor, slice};
use streams::{take, Plane};
use xp_core::{
    font::{
        raw::{BuiltinGlyph, BuiltinPlanes, FontData, Glyph},
        Font,
    },
    glyph::Draw,
};

unsafe extern "C" {
    static font_faces: [*const FontData; 21];
    fn native_glyph(face: *const FontData, i: u32) -> Glyph;
}

fn canonical(g: Glyph) -> [u8; 16] {
    let mut a = [0; 16];
    a[..2].copy_from_slice(&[g.width, g.height]);
    a[2..4].copy_from_slice(&g.advance_x.to_le_bytes());
    a[4..6].copy_from_slice(&g.left.to_le_bytes());
    a[6..8].copy_from_slice(&g.top.to_le_bytes());
    a[8..10].copy_from_slice(&g.data_length.to_le_bytes());
    a[12..].copy_from_slice(&g.data_offset.to_le_bytes());
    a
}

fn faces() -> [&'static FontData; 21] {
    // SAFETY: linked generated C++ tables have static storage. The probe
    // checks interval bounds and record layout before traversing the tables.
    assert_eq!(size_of::<FontData>(), 216);
    unsafe { font_faces.map(|p| &*p) }
}

#[test]
fn all_records_and_pictures() {
    let golden = std::fs::read("oracle").unwrap();
    let packed = std::fs::read("planes").unwrap();
    let mut src = Cursor::new(packed.as_slice());
    let pairs = take::<1348>(&mut src);
    let model = take::<6912>(&mut src);
    let mut metadata = Vec::new();
    let mut at = 0;
    let mut counts = [0, 0];
    for (id, font) in faces().into_iter().enumerate() {
        let noto = !font.groups.is_null();
        let plane = Plane::read(&mut src, noto);
        assert!(font.compact && font.is2_bit == noto);
        // SAFETY: immutable aggregate from the linked generator. Only valid
        // indices of the face are passed to either reader. Consume each loan
        // before a cache miss can replace the scratch bytes.
        unsafe {
            macro_rules! append {
                ($($x:expr),*)=>{$(metadata.extend($x.to_le_bytes());)*}
            }
            append!(
                font.interval_count,
                font.advance_y,
                font.ascender,
                font.descender,
                font.group_count,
                font.kern_left_entry_count,
                font.kern_right_entry_count,
                font.kern_left_class_count,
                font.kern_right_class_count,
                font.ligature_pair_count
            );
            let face = xp_core::font::Font::new(font);
            let mut end = 0;
            for v in slice::from_raw_parts(font.intervals, font.interval_count as usize) {
                append!(v.first, v.last, v.offset);
                if v.first > end {
                    assert_eq!(face.glyph_index(end), None, "interval gap");
                    assert_eq!(face.glyph_index(v.first - 1), None, "interval gap");
                }
                for cp in v.first..=v.last {
                    let i = (v.offset + cp - v.first) as usize;
                    assert_eq!(face.glyph_index(cp), Some(i), "interval index");
                }
                end = v.last + 1;
            }
            assert_eq!(face.glyph_index(end), None);
            if noto {
                for g in slice::from_raw_parts(font.groups, font.group_count as usize) {
                    append!(
                        g.compressed_offset,
                        g.compressed_size,
                        g.uncompressed_size,
                        g.glyph_count,
                        0u16,
                        g.first_glyph_index
                    );
                }
            }
            let last = &*font.intervals.add(font.interval_count as usize - 1);
            let n = (last.offset + last.last - last.first + 1) as usize;
            assert_eq!(plane.len(), n);
            let mut owner = cache::Reader::new();
            let mut logical = 0;
            let mut original = HashMap::new();
            let mut starts = HashMap::new();
            let mut relocated = HashMap::new();
            for i in 0..n {
                let row: &[u8; 16] = golden[at..at + 16].try_into().unwrap();
                let g = font.glyph_at(i);
                let mut expanded = native_glyph(font, i as u32);
                assert_eq!(canonical(g), canonical(expanded), "C++ and Rust disagree");
                assert_eq!(
                    font.record(i),
                    font.glyph.cast::<BuiltinGlyph>().add(i).cast()
                );
                if noto {
                    if slice::from_raw_parts(font.groups, font.group_count as usize)
                        .iter()
                        .any(|g| g.first_glyph_index as usize == i)
                    {
                        logical = 0;
                    }
                    assert_eq!(expanded.data_offset, 0);
                    expanded.data_offset = logical;
                    logical += u32::from(g.data_length);
                } else {
                    let a = *starts.entry(g.data_offset).or_insert(i);
                    let b = *relocated.entry(plane.offset(i)).or_insert(i);
                    assert_eq!(a, b, "bitmap identity");
                    assert_eq!(a, *original.entry(logical).or_insert(i));
                    expanded.data_offset = logical;
                    logical += u32::from(g.data_length);
                }
                assert_eq!(&canonical(expanded), row, "frozen metric {id}/{i}");
                at += 16;
                let end = at + g.data_length as usize;
                let expected = &golden[at..end];
                if !expected.is_empty() {
                    assert_eq!(
                        owner.picture(font, &g, i),
                        expected,
                        "stock pixels {id}/{i}"
                    );
                }
                plane.check(i, &pairs, &model, row, expected);
                at = end;
                counts[usize::from(noto)] += 1;
            }
            if !noto {
                let last = font.glyph_at(n - 1);
                let extent = last.data_offset + u32::from(last.data_length);
                assert!((0..n).all(|i| {
                    let g = font.glyph_at(i);
                    g.data_offset + u32::from(g.data_length) <= extent
                }));
            }
        }
    }
    assert_eq!(counts, [6555, 17160]);
    assert_eq!(metadata, std::fs::read("metadata").unwrap());
    assert_eq!(at, golden.len());
    assert_eq!(src.position() as usize, packed.len());
}

// Include two different codepoints with identical nonempty ink and geometry.
// If the generator aliases them, the borrowed list and gray plan both shrink.
fn jobs(data: &FontData) -> Vec<u32> {
    let mut result: Vec<_> = "test_reader_rendering_matrix.epub"
        .chars()
        .map(u32::from)
        .collect();
    let mut seen = HashMap::new();
    // SAFETY: iterate only the static, contiguous UI table.
    unsafe {
        for iv in slice::from_raw_parts(data.intervals, data.interval_count as usize) {
            for cp in iv.first..=iv.last {
                let g = data.glyph_at((iv.offset + cp - iv.first) as usize);
                if g.data_length == 0 {
                    continue;
                }
                let pixels = slice::from_raw_parts(
                    data.bitmap.add(g.data_offset as usize),
                    g.data_length as usize,
                );
                if let Some(other) = seen.insert((g.width, g.height, pixels), cp) {
                    result.extend([other, cp, other, cp]);
                    return result;
                }
            }
        }
    }
    panic!("no equal-ink identity witness");
}
#[derive(Debug, PartialEq)]
struct Counts {
    flash: [usize; 6],
    files: [usize; 6],
    gray: (usize, usize, usize, usize),
    status: (usize, usize, usize, i32),
}
fn observe(data: &FontData, chars: &[u32]) -> Counts {
    // SAFETY: data and its payload outlive all three consumers. No view is
    // retained after returning the numeric observations.
    unsafe {
        let mut files = Vec::new();
        let mut gray = Vec::new();
        let face = Font::new(data);
        for (j, &cp) in chars.iter().enumerate() {
            let g = data.glyph_at(face.glyph_index(cp).unwrap());
            let bits = data.bitmap.add(g.data_offset as usize);
            let picture = slice::from_raw_parts(bits, g.data_length as usize);
            let draw = Draw {
                glyph: g,
                x: 32 + 10 * j as i32,
                y: 80,
                state: 0,
                ..std::mem::zeroed()
            };
            files.push((cp, draw, picture));
            gray.push(Bitmap {
                bits,
                width: g.width,
                height: g.height,
                two_bit: false,
                kind: PaintKind::Bitmap,
            });
        }
        let owner = font_registry::Owner(data);
        let alphabet = status_glyphs::Alphabet::from_fonts(&owner, 1).unwrap();
        assert_eq!(
            alphabet.owned_bytes(),
            0,
            "built-in status bitmap allocation"
        );
        let label = b"10:20 AM 80%";
        let mut placed = Vec::new();
        alphabet.placements(0, 0, label, |_, _, p, w, h, _| placed.push((p, w, h)));
        let mut addresses = std::collections::HashSet::new();
        for (&ch, &(ptr, w, h)) in label.iter().filter(|&&ch| ch != b' ').zip(&placed) {
            let g = data.glyph_at(face.glyph_index(ch.into()).unwrap());
            assert_eq!(
                (ptr, w, h),
                (data.bitmap.add(g.data_offset as usize), g.width, g.height)
            );
            addresses.insert(ptr);
        }
        Counts {
            flash: ui_plan::counts(data, &files, false),
            files: ui_plan::counts(data, &files, true),
            gray: gray::counts(&gray),
            status: (
                placed.len(),
                addresses.len(),
                size_of_val(&*alphabet),
                alphabet.width(label),
            ),
        }
    }
}

#[test]
fn retained_identity() {
    let packed = std::fs::read("planes").unwrap();
    let mut src = Cursor::new(packed.as_slice());
    src.set_position(1348 + 6912);
    let mut seen = Vec::new();
    for face in faces() {
        let plane = Plane::read(&mut src, face.is2_bit);
        if face.is2_bit {
            continue;
        }
        let indices = jobs(face);
        let before = observe(face, &indices);
        // SAFETY: the immutable compact descriptor has one direct offset per
        // word. Both the replacement array and pool outlive observe().
        let old = unsafe { &*face.glyph_to_group.cast::<BuiltinPlanes>() };
        let mut offsets: Vec<u16> = (0..plane.len())
            .map(|i| plane.offset(i).try_into().unwrap())
            .collect();
        let new_planes = BuiltinPlanes {
            offsets: core::ptr::NonNull::from(&mut offsets[0]),
            ..*old
        };
        let after = FontData {
            bitmap: plane.data.as_ptr(),
            glyph_to_group: std::ptr::from_ref(&new_planes).cast(),
            ..*face
        };
        assert_eq!(
            before,
            observe(&after, &indices),
            "retained address classes"
        );
        seen.push(before);
    }
    assert_eq!(seen.len(), 5);
    for (actual, (n, width)) in
        seen.iter()
            .zip([(17, 140), (18, 139), (17, 164), (17, 162), (18, 109)])
    {
        assert_eq!(actual.flash, [37, n, 3, 2, 2344, 104 + 24 * n]);
        assert_eq!(actual.files, [37, n, 3, 2, 2344 + 8 * n, 104 + 24 * n]);
        assert_eq!(actual.gray, (37, n, 222 + 16 * n, 12376));
        assert_eq!(actual.status, (10, 8, 800, width));
    }
}

#[test]
fn field_limits_and_full_fallback() {
    unsafe extern "C" {
        static edge_faces: [*const FontData; 4];
    }
    // SAFETY: the host links four generated faces with seven records each.
    unsafe {
        for (id, ptr) in edge_faces.iter().enumerate() {
            let f = &**ptr;
            let compact = id < 2;
            assert_eq!(f.compact, compact);
            let depth = if id % 2 == 0 { 8 } else { 4 };
            for (i, w) in [0u8, 1, 3, 4, 5, 63, if compact { 62 } else { 255 }]
                .into_iter()
                .enumerate()
            {
                let g = f.glyph_at(i);
                assert_eq!(
                    (g.width, g.height, g.advance_x),
                    (w, 3, if compact { 1023 } else { u16::MAX })
                );
                assert_eq!(
                    (g.left, g.top),
                    if compact { (-128, 127) } else { (-129, 128) }
                );
                assert_eq!(canonical(g), canonical(native_glyph(f, i as u32)));
                assert_eq!(g.data_length, (u16::from(w) * 3).div_ceil(depth));
                assert_eq!(
                    g.data_offset,
                    if !compact && i == 0 {
                        65536
                    } else {
                        i as u32 * 200
                    }
                );
            }
        }
    }
}

#[test]
fn damaged_streams_stay_in_bounds() {
    // This copy of the shipping loop is compiled with integer checks.
    // Arbitrary data may make bad pixels but cannot touch the guards.
    let mut model = [[128; 3]; 2304];
    let mut bytes = [0; 256];
    let mut seed = 37u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as u8
    };
    for n in 0..=255 {
        for b in &mut bytes {
            *b = next();
        }
        for p in &mut model {
            *p = [next(), next(), next()];
        }
        let w = if n % 2 == 0 { 63 } else { next() & 63 };
        let h = if n % 3 == 0 { 63 } else { next() & 63 };
        let len = (usize::from(w) * usize::from(h)).div_ceil(4);
        let mut buf = vec![0xa5; len + 2];
        assert!(stream::unpack(&bytes[..n], &model, w, h, &mut buf[1..=len]));
        assert_eq!((buf[0], buf[len + 1]), (0xa5, 0xa5));
        assert!(
            !stream::unpack(&bytes[..n], &model, w, h, &mut buf[1..]),
            "bad extent"
        );
    }
    assert!(
        !stream::unpack(&[], &model, 64, 1, &mut [0; 16]),
        "invalid width"
    );
}

#[test]
fn status_clock_uses_builtin_only_for_missing_letter() {
    use xp_core::font::raw::Interval;

    let mut direct = faces().into_iter().filter(|f| !f.is2_bit);
    let primary = direct.next().unwrap();
    let fallback = direct.last().unwrap();
    // SAFETY: only the interval view changes. Both linked faces, the subset
    // and the owner remain live until the detached alphabet has been checked.
    unsafe {
        let font = Font::new(primary);
        let intervals: Vec<_> = b" %0123456789:AM"
            .iter()
            .map(|&c| Interval {
                first: c.into(),
                last: c.into(),
                offset: font.glyph_index(c.into()).unwrap() as u32,
            })
            .collect();
        let subset = FontData {
            intervals: intervals.as_ptr(),
            interval_count: intervals.len() as u32,
            ..*primary
        };
        let owner = font_registry::Owner(&subset);
        assert!(status_glyphs::Alphabet::freeze(&owner, 1, &subset, None, true).is_none());
        let clock =
            status_glyphs::Alphabet::freeze(&owner, 1, &subset, Some(fallback), true).unwrap();
        let mut expected = b"9:00PM".iter();
        clock.placements(0, 0, b"9:00 PM", |_, _, bits, w, h, _| {
            let c = *expected.next().unwrap();
            let face = if c == b'P' { fallback } else { primary };
            let g = face.glyph_at(Font::new(face).glyph_index(c.into()).unwrap());
            assert_eq!((w, h), (g.width, g.height));
            let len = usize::from(g.data_length);
            assert_eq!(
                slice::from_raw_parts(bits, len),
                slice::from_raw_parts(face.bitmap.add(g.data_offset as usize), len)
            );
        });
        assert!(expected.next().is_none());
    }
}
