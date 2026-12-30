# Reader goldens through 5937ec3a

The Unicode capture uses the upstream text helpers and the old truncation
helper removed by 82bd44e4, which the host oracle still exercises. The bidi
reference includes ec17c4ed, which mirrors brackets before reordering.
In TextGolden this changes 1,544 group hashes and 256 mixed-direction
samples. All 256 change the draw trace, 92 also change metrics, and
the logical glyph lists stay identical. TextDrawGolden changes 52 groups.
The two bidi overlays retain the original captures.
7f04359f covers Hebrew and Arabic marks. 10b96e6f and f79c9a76 share the
Greek, Cyrillic and Latin case rules. 22ac5b74 changes malformed TXT and
Markdown input at conversion time. The TXT golden uses the upstream converter.

The section tests project the old headers and absolute offsets to v80 before
comparing page bodies. The original captures remain in the archive. The v80
overlays cover five changed section bodies out of 312 and nine layout traces.

* 4b6fdece disables heading hyphenation. In `test_kerning_ligature` configuration
  1, items 2, 8 and 9 keep Typographer's, Western and Challenge whole.
  These three layouts also change the chapter operation traces.
* 522b4f0d prevents a break before closing punctuation. In the same book,
  item 7 keeps the closing quotes with Well… and Vraiment… in configurations
  0 and 2. Configuration 1 changes the layout trace alone. In `test_supsub`
  item 7 all three configurations lose the break opportunity before a period
  without changing the serialized lines. In the real-font page corpus the
  changed records are 7/8 in configurations 0 and 2 and 7/10 in 3.
  The pixels on those pages stay identical.
* 92e8714a changes the shaded background pixels on synthetic page 0/0 in
  configurations 0 through 3. It does not change word positions.

The format also carries rounded advances (d836ed4c), visual Indic words
(472021cb), publisher policy (c84f63ed), text transformations (0528c2f7)
and first-line small caps (bd663a13). These add no other section-body
differences in this corpus. The CSS fixtures use the upstream parser.

Run TextGoldens, BidiDiff, TxtStreamOracle, SectionGoldens and PageGolden
with CTest. SectionGoldens checks section bytes, layout and chapter operations.
