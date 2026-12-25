//! Table reads against C++, also outside the table and in unsorted tables.

use shape_diff::{RawTable, Rng};
use xp_shape::{
    sort::stable_sort,
    table::{class_of, coverage_index, Table},
};

extern "C" {
    fn ot_table_reads(
        data: *const u8,
        length: u32,
        offset: u32,
        out: *mut u32,
        tables: *mut RawTable,
    );
    fn ot_coverage_index(data: *const u8, length: u32, glyph: u32) -> i32;
    fn ot_class_of(data: *const u8, length: u32, glyph: u32) -> u16;
}

#[test]
fn reads_match_inside_and_outside() {
    let rng = Rng::new(10);
    for run in 0..200_000 {
        // Small values make offsets that land inside.
        let bytes: Vec<u8> = (0..rng.below(40))
            .map(|_| {
                let limit = rng.pick(&[1, 1, 2, 40, 256]);
                rng.below(limit) as u8
            })
            .collect();
        let near = rng.below(bytes.len() + 6) as u32;
        let offset = rng.pick(&[near, near, near, near, u32::MAX - near, near << 28]);
        let table = Table::new(&bytes);
        let rust = [
            table.u8(offset).into(),
            table.u16(offset).into(),
            table.s16(offset) as u32,
            table.u24(offset),
            table.u32(offset),
            table.has(offset, 3).into(),
            table.count16(offset, offset.wrapping_add(2), 6).into(),
        ];
        let mut cxx = [0; 7];
        let mut views = [RawTable::NONE; 3];
        unsafe {
            ot_table_reads(
                bytes.as_ptr(),
                bytes.len() as u32,
                offset,
                cxx.as_mut_ptr(),
                views.as_mut_ptr(),
            )
        }
        assert_eq!(rust, cxx, "run {run}, offset {offset} of {bytes:?}");
        let rust = [
            table.at(offset),
            table.offset16(offset),
            table.offset32(offset),
        ];
        for (rust, cxx) in rust.into_iter().zip(views) {
            assert!(cxx.is(rust), "run {run}, offset {offset}: {rust:?} {cxx:?}");
        }
    }
}

#[test]
fn coverage_and_classes_match() {
    let rng = Rng::new(11);
    let mut found = [0u32; 2];
    for run in 0..60_000 {
        let count = rng.below(12);
        let span = rng.pick(&[20, 300, 0x10000]);
        let mut values: Vec<u16> = (0..3 * count).map(|_| rng.below(span) as u16).collect();
        let format = rng.pick(&[1u16, 1, 2, 2, 2, 0, 3]);
        // Sorted as in a good font, or not.
        if rng.one_in(2) {
            values.sort();
        }
        let declared = if rng.one_in(6) {
            rng.next() as u16
        } else {
            count as u16
        };
        let mut words = vec![format, declared];
        words.extend(&values);
        let mut bytes = shape_diff::words(&words);
        bytes.truncate(bytes.len() - if rng.one_in(4) { rng.below(4) } else { 0 });
        let table = Table::new(&bytes);
        for _ in 0..30 {
            let near = values
                .get(rng.below(values.len() + 1))
                .copied()
                .unwrap_or(0);
            let glyph = rng.pick(&[
                near.into(),
                u32::from(near) + 1,
                rng.next() as u32,
                0x10000 + 5,
            ]);
            let (index, class) = unsafe {
                (
                    ot_coverage_index(bytes.as_ptr(), bytes.len() as u32, glyph),
                    ot_class_of(bytes.as_ptr(), bytes.len() as u32, glyph),
                )
            };
            let rust = coverage_index(table, glyph);
            assert_eq!(
                rust.map_or(-1, |i| i as i32),
                index,
                "run {run}, glyph {glyph}: {words:?}"
            );
            assert_eq!(class_of(table, glyph), class, "run {run}, glyph {glyph}");
            found[0] += u32::from(index >= 0);
            found[1] += u32::from(class > 0);
        }
    }
    assert!(found.iter().all(|&n| n > 10_000), "{found:?}");
}

#[test]
fn sort_is_stable() {
    let rng = Rng::new(12);
    for _ in 0..5_000 {
        let mut items: Vec<(u8, usize)> = (0..rng.below(40))
            .map(|i| (rng.below(8) as u8, i))
            .collect();
        let mut expected = items.clone();
        expected.sort_by_key(|item| item.0);
        stable_sort(&mut items, |a, b| a.0 < b.0);
        assert_eq!(items, expected);
    }
}
