# The C++ shaper of CrossPoint

Copies of the Indic shaper that the firmware used before `rust/crates/xp-shape`: `lib/OtShaper`,
`ComplexShaper` and `ShapingTokens.h` of `lib/EpdFont`, and the Indic files of `lib/Utf8`. The
firmware does not compile them. They stay as they are, so that the tests can compare the Rust
shaper with them:

- [`test/shape_diff`](../shape_diff/README.md) compares every result of the two shapers;
- [`test/font_shaping`](../font_shaping) takes its expected texts from here;
- `test/ot_shaper`, `test/complex_shaper` and `test/indic_text` compare this copy with HarfBuzz
  and with fixed results.

`OtShaper/OtUnicodeData.h` and `OtShaper/OtSyllableMachines.h` are generated from HarfBuzz by
`scripts/gen_ot_shaper_tables.py` and `scripts/gen_ot_shaper_machines.py`.
`scripts/gen_xp_shape_tables.py` makes the tables of the Rust shaper from those two files.

To take a new version of HarfBuzz or a change of CrossPoint's shaper, change this copy and the
Rust crate together.
