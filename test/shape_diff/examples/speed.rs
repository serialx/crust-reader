//! Times both shapers on the host, compiled for size as in the firmware (`--release`).
//!
//!   cargo run --release --example speed

use shape_diff::{layout_fonts, without_tables, CxxFace, CxxFaceData, CxxPlan};
use std::{hint::black_box, time::Instant};
use xp_shape::{
    face::{Face, FaceTables},
    plan::{Plan, Script},
};

extern "C" {
    fn ot_face_nominal_glyph(face: *const CxxFaceData, cp: u32, glyph: *mut u32) -> bool;
    fn ot_face_advance(face: *const CxxFaceData, glyph: u32) -> i32;
    fn ot_face_glyph_props(face: *const CxxFaceData, glyph: u32) -> u16;
}

/// Nanoseconds per call: the median of 15 rounds, C++ and Rust in turn.
fn compare(what: &str, calls: u32, mut cxx: impl FnMut(u32), mut rust: impl FnMut(u32)) {
    let mut times = [Vec::new(), Vec::new()];
    for _ in 0..15 {
        let start = Instant::now();
        (0..calls).for_each(&mut cxx);
        times[0].push(start.elapsed());
        let start = Instant::now();
        (0..calls).for_each(&mut rust);
        times[1].push(start.elapsed());
    }
    let [cxx, rust] = times.map(|mut times| {
        times.sort();
        times[7].as_secs_f64() * 1e9 / f64::from(calls)
    });
    println!(
        "{what:28} C++ {cxx:9.1} ns   Rust {rust:9.1} ns   {:+.1} %",
        (rust / cxx - 1.0) * 100.0
    );
}

fn main() {
    let fonts = layout_fonts();
    let font = fonts
        .iter()
        .find(|font| font.name.contains("Devanagari"))
        .unwrap();
    let plain = without_tables(&font.bytes, &[b"CPac", b"CPpl"]);
    let script = Script::Devanagari;

    for (name, bytes) in [("layout font", &font.bytes), ("plain font", &plain)] {
        let face = Face::new(&FaceTables::from_sfnt(bytes).unwrap()).unwrap();
        let cxx = CxxFace::new(bytes).unwrap();
        println!("{name}");
        compare(
            "open",
            200,
            |_| drop(black_box(CxxFace::new(bytes))),
            |_| {
                black_box(Face::new(&FaceTables::from_sfnt(bytes).unwrap()));
            },
        );
        compare(
            "build a plan",
            20,
            |_| assert!(black_box(CxxPlan::new()).build(&cxx, script, &[0; 4])),
            |_| assert!(black_box(Plan::new()).build(&face, script, &[])),
        );
        if name == "layout font" {
            compare(
                "load a plan",
                400,
                |_| assert!(black_box(CxxPlan::new()).load(&cxx, script, &[0; 4])),
                |_| assert!(black_box(Plan::new()).load(&face, script, &[])),
            );
        }
        let glyphs = face.glyph_count();
        compare(
            "map a character",
            100_000,
            |i| {
                let mut glyph = 0;
                unsafe { ot_face_nominal_glyph(cxx.as_ptr(), 0x900 + i % 128, &mut glyph) };
                black_box(glyph);
            },
            |i| {
                black_box(black_box(&face).nominal_glyph(0x900 + i % 128));
            },
        );
        compare(
            "glyph properties, advance",
            100_000,
            |i| unsafe {
                black_box(ot_face_glyph_props(cxx.as_ptr(), i % glyphs));
                black_box(ot_face_advance(cxx.as_ptr(), i % glyphs));
            },
            |i| {
                let face = black_box(&face);
                black_box(face.glyph_props(i % glyphs));
                black_box(face.advance(i % glyphs));
            },
        );
    }
}
