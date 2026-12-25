# Rust shaper against the C++ shaper

`rust/crates/xp-shape` is a port of CrossPoint's shaper in [`test/shaper_reference`](../shaper_reference). This crate links the
C++ shaper into Rust tests and compares the two: results must be the same for every font and
text, also for damaged fonts.

```sh
cd test/shape_diff
cargo test                              # memory limits of boards with PSRAM
cargo test --features internal-memory   # memory limits of boards without PSRAM
python3 no_panic.py                     # no call that can panic or abort
python3 no_panic.py --frames            # also each stack frame on the ESP32-C3
cargo run --release --example speed     # host time of both shapers
```

CTest runs the first three as `ShapeDiff`, `ShapeDiffInternalMemory` and `ShapeNoPanic`.

| Variable | Use |
| --- | --- |
| `XP_SHAPE_FONTS` | A folder with more `.ttf` and `.otf` files, for example the Noto Indic fonts |
| `XP_SHAPE_TEXTS` | A folder of text files with one text per line, for `tests/lookup.rs` and `tests/service.rs`. `test/ot_shaper/generate_corpus.py <folder>` writes one |
| `XP_SHAPE_RANDOM_FONTS` | How many random fonts `tests/lookup.rs` (3000 by default) and `tests/service.rs` (600) make |
| `XP_SHAPE_ROUNDS` | Multiplies the texts of `tests/shaper.rs` and `tests/service.rs` |
| `OT_SHAPER_DIR`, `COMPLEX_SHAPER_DIR` | Another copy of the reference, for `test/shaper_reference/OtShaper` and `test/shaper_reference/ComplexShaper.cpp`. Plant a difference in a copy to see a test fail |
| `CXX`, `CXXFLAGS` | Compiler and extra flags for the reference |

| Test file | Compares |
| --- | --- |
| `tests/buffer.rs` | Memory layouts, buffer operations, glyph values, digests |
| `tests/table.rs` | Every table read inside and outside the table, coverage and class searches |
| `tests/face.rs` | Character map in each format, metrics, glyph classes, lookups, lookup filters, scaling |
| `tests/plan.rs` | Every field of a plan: all fonts, scripts and languages, damaged fonts, made-up tables |
| `tests/lookup.rs` | The whole buffer after each lookup, and "would substitute" |
| `tests/shaper.rs` | The shaping sequence after each phase, and whole runs with the Rust lookups |
| `tests/shaper_heap.rs` | Whole runs when memory is refused |
| `tests/service.rs` | Text in, tokens out, against `ComplexShaper`: card fonts and font files, languages, caches, texts in pieces on a tight heap, the memo |
| `tests/heap.rs` | The sizes asked for, and plans and buffers when memory is refused |

One result differs on purpose. For a character map with exactly 2^31 groups the C++ search
computes `INT_MIN - 1`, which is undefined, and may never end: `c++ -O0` gives an endless
search. The port finds no glyph, so the text stays unshaped (`tests/service.rs`).

## Lookups

`tests/lookup.rs` compares the whole buffer after each lookup. `bridge/lookup.cpp` compiles the
C++ main sequence a second time with a hook in place of each lookup, so real text brings the
buffers. Other tests apply every lookup of a font to random buffers. `tests/random_font` makes
fonts with every lookup type and format, which nest up to and past the limit.

This compares the speed of the lookups alone, on this computer:

```sh
cargo test --release --test lookup -- --ignored --nocapture lookup_speed
```

## Adding tests

`src/lib.rs` has what tests share: fonts, a C++ `Face`, a C++ `Buffer` that takes and gives
`Snapshot`s, damaged fonts and a repeatable random source. A new subject gets its own
`bridge/<name>.cpp`, which `build.rs` finds by itself, and its own `tests/<name>.rs`.

Glyph infos, glyph positions, digests and scales have the same memory layout in both
languages, so a test can pass pointers to them. `tests/buffer.rs` compares the layouts.
