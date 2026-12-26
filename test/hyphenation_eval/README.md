# C++ hyphenation reference outputs

The default Rust and C++ golden tests use 652 distinct byte strings and 15,648
ordered break lists. The selection includes 64 words from each of nine corpora
plus every handwritten edge input in `prepare_golden_words.py`. The corpus resources are
already 1.12 MB, so this sample keeps this whole directory below 1.5 MB.

For each corpus, rank unique words by SHA256 of the bytes
`crosspoint-hyphenation-v1\0<corpus filename>\0<word>` (raw word bytes break ties),
then take the first 64. Union those words with all edge inputs, deduplicate, and
retain the full capture's input order. Edges cover explicit/soft hyphens,
apostrophes, footnotes, word-length limits, combining marks, CJK and malformed
UTF-8. Hex encodes the inputs; `-` denotes an empty input. Comment lines start
with `#`.

The break file keeps one tag per distinct behavior (eleven language IDs and the
unknown language) and both fallback flags. Each row is
`tag fallback wordIndex [byteOffset:insertHyphen ...]`. `golden-tags.txt` records
all 31 original tags' registry IDs, captured from the original C++ resolver;
`-` denotes the empty tag. Both test suites check that mapping separately.

The full reference is an external evidence archive, `m1-goldens-full`, containing
`golden-words.txt`, `golden-breaks.txt.gz`, the capture executable and sources,
and a manifest with SHA256 hashes of the uncompressed files. It has 43,471 inputs
and 2,695,202 ordered break lists. The compact outputs are filtered from that
C++ reference, never regenerated from the Rust implementation.

Regenerate the compact files with:

```sh
python3 test/hyphenation_eval/prepare_golden_words.py --full-dir /path/to/m1-goldens-full
```

`--output-dir /tmp/hyphen-subset` allows comparison without replacing fixtures.
To verify the full archived set instead of the default compact set:

```sh
XP_HYPHEN_GOLDEN_FULL=/path/to/m1-goldens-full cargo test --manifest-path rust/Cargo.toml -p xp-core
XP_HYPHEN_GOLDEN_FULL=/path/to/m1-goldens-full build/test/hyphenation_eval/HyphenationEvaluationTest --gtest_filter='HyphenationGolden.*'
```

The Rust full path requires `gzip` on PATH; the C++ host test links zlib and reads
the archive directly. Neither affects firmware dependencies or behavior.
`GoldenDump.cpp` is the original capture tool: build it with the archived C++
implementation, not the Rust facade, when checking reference provenance.

## Full table comparison

Run `RUSTC_BOOTSTRAP=1 python3 test/hyphenation_eval/compare.py` with the
repository Rust toolchain. This separate full test builds both readers against
the same text predicates and checks ordered byte offsets and insertion flags
with and without fallback. Two more builds plant wrong scores in a temporary
copy of the production reader. Each must produce a mismatch.

`frozen/` contains the reader and licensed Hypher tries from 4f91fe59b
(see licenses/hyphenation.txt). Keep them fixed when changing the encoding.
The SIZE-O inputs are the public hyphenation fixtures here, seeded pattern
walks, and a sample of the local system dictionary (/usr/share/dict/words on
macOS). Supply another local path with --dictionary. With no dictionary the
test still covers fixtures, walks, every pattern and its prefixes and suffixes,
and the 65,534-byte WordStore limit. No system dictionary is redistributed.

The comparison also builds a reader with truncated and bit-flipped tables
and checks that no breaks are emitted. It separately probes malformed data
past the integrity check with overflow checking enabled.
`python3 test/hyphenation_eval/generator_test.py` checks byte-for-byte
regeneration of every table and rejection of malformed input.
