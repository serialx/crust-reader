# Font table differential tests

`FontDiff` compares allocation-free Rust readers with the frozen `4436ccc2` EpdFont and
the frozen `7bab9148` SdCardFont adapter in `test/sdfont_legacy`. It visits all 21 built-in font/style tables: every
interval codepoint, interval boundaries and absent codepoints, every left/right
kerning-table pair (including zero pairs), ligatures and chains, malformed UTF-8
lookahead, and solid-block fallback metrics. The CTest
`FontBuiltinGolden` checks the cumulative field hashes in `builtin-oracle.txt`
separately from direct Rust comparisons. It covers 25,076 glyph cases,
5,824,442 kerning pairs and 756 ligature sequences. Padding is excluded.

The pre-port capture at `df85d23bb` used the tables from `c9330408`.
Commit `96f24dc1c` synced all 21 faces from CrossPoint `5937ec3ab`,
including the Noto tab interval and new Ubuntu metrics. The capture here
uses the original built-in collector with the C++ reader and source tables
from `5937ec3ab`. The only lookup change is passing scratch to
`getGlyph`. The pre-port C++ reader on those tables gives the same stream.
The generated packed representation has a separate [byte and address
check](../font_pack/README.md).

```sh
cmake -S test/font_diff -B build/font-diff
cmake --build build/font-diff -j 6
ctest --test-dir build/font-diff --output-on-failure
build/font-diff/FontDiff /path/to/public.cpfont /path/to/private.cpfont
```

The default test generates a public synthetic four-style `.cpfont` v4 in the
build directory, with zero advances, dense kerning, ligature chains, replacement
and quotation glyphs, and a non-BMP interval. Additional files are supplied
explicitly and never copied into this directory. To generate a real public font,
use `lib/EpdFont/scripts/fontconvert_sdcard.py` with the repository's NotoSerif
sources and `--size 14 --intervals latin-ext`; its normal Python dependencies are
required. Private font files and their results belong outside the repository.

The existing host storage stub lends file bytes to that historical SdCardFont loader.
The test prepares advances using `buildAdvanceTable`, the operation called by
`GfxRenderer::ensureSdCardFontReady`, then prewarms resident glyph/kern tables,
clears caches and releases resident storage. At each stage, every Unicode
codepoint is checked for coverage, advance presence/value and glyph residency.
The Rust scan must perform zero storage reads. Every C++ interval miss is
reported as `NotResident`, including an overflow-ring hit: the ring is accessed
through the C++ miss handler and remains outside the Rust view. Every Rust
allocation attempt fails during the tests, and the attempt count must stay zero.
This tests font preparation directly, not GfxRenderer's bidi/token preparation;
that integration is covered by the text oracle and native measurement tests.

Test-only private-member inspection exposes resident advance and coverage tables.
Production code, allocation policy and cache visibility are unchanged. The native
view borrows the resolved style's current EpdFontData, sorted AdvanceEntry array,
and full coverage intervals (packed BMP or full-width). Its EpdFontData already
contains the resident mini kerning tables and loaded ligatures; the full on-disk
kerning matrix is never retained. Views must end before *any* cache mutation,
including advance growth, prewarm, eviction, font unload or a glyph miss callback.
Reconstruct the view afterward. The historical adapter uses
`SdCardFont::metricViews`; the shipping Rust owner supplies its own scoped views.

`Font::advance` preserves a cached zero as `Some(0)`, distinct from `None`.
The current renderer uses zero to trigger full metrics for non-combining glyphs,
and checks advance-table availability across styles before selecting that path.
Neither rule should be inferred from presence in a single style's view.
Kerning and ligatures read exactly the current EpdFontData, including empty mini
kerning on metadata-only preparation. No attempt is made to infer on-disk pairs.

`Layout.h` asserts every field offset, size and alignment in the production
EpdFontData, glyph, interval, compression-group, packed kerning and ligature
structures. `SdLayout.h` checks the private advance/BMP layouts and the test ABI.
Matching Rust const assertions compile for 32-bit and 64-bit pointer widths.
To check the C3 side without firmware changes:

```sh
~/.platformio/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-g++ \
  -std=c++20 -march=rv32imc -mabi=ilp32 -DXP_APP_TEST \
  -Itest/sdfont_legacy -Itest/sdfont_legacy/abi -Ilib/EpdFont \
  -Irust/crates/xp-ffi/include -c test/font_diff/Abi.cpp -o build/font-diff/abi-c3.o
```

The SD lookup FFI is a historical differential-test surface and has no firmware caller. The Rust
inherent methods expose raw 12.4 advances, 4.4 kerning, glyph values, coverage,
ligatures and line metrics through `Font::data()`. Loading, bitmap decompression,
style selection and caches belong to the shipping Rust owner; the native
SdCardFont implementation remains only as a historical test adapter.

## TTF integration boundary

The Rust vector owner
(`xp-core::font::vector_owned::registration::Registered`) publishes line metrics,
glyph/coverage/bitmap/kerning handlers and a small GSUB-derived ligature table;
it does not publish intervals or a
resident glyph array. Faces initialize lazily, and their ligature table changes
when the first fault initializes a style. Its glyph vectors, slot indices and
kerning cache are private and may move or flush during a fault. A stable
resident view is therefore not available through the current EpdFontData.

Production measurement retains callbacks for dynamic TTF operations. Generic
Rust lookups return `NotResident` for glyph misses and `None` for dynamic coverage or kerning;
they never invoke those handlers. CJK kerning still returns zero before the
handler, matching EpdFont. The measurement engine releases each borrowed view before
faulting and reads current metrics/ligatures afterward. See the
[production contract](../../docs/contributing/rust.md#native-text-measurement)
and [vector owner tests](../vector_font/owned/README.md) for shipping TTF coverage;
the text oracle retains a frozen native vector adapter.
