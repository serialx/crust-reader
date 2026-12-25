# Rust shaper against the C++ shaper

`rust/crates/xp-shape` is a port of [`lib/OtShaper`](../../lib/OtShaper). This crate links the
C++ shaper into Rust tests and compares the two: results must be the same for every font and
text, also for damaged fonts.

```sh
cd test/shape_diff
cargo test                                # nesting limit of boards with PSRAM (8)
cargo test --features two-level-nesting   # limit of boards without PSRAM (2)
python3 no_panic.py                       # no call that can panic or abort
python3 no_panic.py --frames              # also each stack frame on the ESP32-C3
```

CTest runs the first three as `ShapeDiff`, `ShapeDiffTwoLevels` and `ShapeNoPanic`.

| Variable | Use |
| --- | --- |
| `XP_SHAPE_FONTS` | A folder with more `.ttf` and `.otf` files, for example the Noto Indic fonts |
| `OT_SHAPER_DIR` | Another copy of the reference. Plant a difference in a copy to see a test fail |
| `CXX`, `CXXFLAGS` | Compiler and extra flags for the reference |

## Adding tests

`src/lib.rs` has what tests share: fonts, a C++ `Face`, a C++ `Buffer` that takes and gives
`Snapshot`s, damaged fonts and a repeatable random source. A new subject gets its own
`bridge/<name>.cpp`, which `build.rs` finds by itself, and its own `tests/<name>.rs`.

Glyph infos, glyph positions, digests and scales have the same memory layout in both
languages, so a test can pass pointers to them. `tests/buffer.rs` compares the layouts.
