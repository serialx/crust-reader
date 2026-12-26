# Built-in font freeze (J5B, ab47132e7)

From the checkout root, run the complete proof on a 64-bit host with the
project Rust toolchain, a C++20 compiler, Python 3 and the ESP RISC-V tools.

```sh
test/font_pack/reproduce.sh build/font-pack
```

Set `RISCV_PREFIX` to the full tool prefix ending in `riscv32-esp-elf-` if
the tools are outside PATH. This command only links a read-only probe for
the C3. There is no firmware build. To run the portable host part alone use
`python3 -B test/font_pack/run.py build/font-pack`. CTest runs this check
as FontPackGolden and runs the extra host faults in FontPackMutations.

The original 21 headers supply all trainer inputs. The two hashes in
`proof.py` freeze the logical records with their pictures and the numeric
face fields with intervals and group entries. Keep those hashes when moving
the physical data. The generated current aggregate is read through C++ and
Rust on the host. The C3 check reads the relocated descriptor, compact
records and blobs from a freestanding object with real target alignment.
For Ubuntu the C3 probe checks every relocated slice against J5B and
the offsets against the independent frozen packer. The host also verifies
start equality classes and the last record end. Both check full fallback.
For Noto the host reconstructs the old logical offsets from the original
group boundaries. It also reads the new anchors, lengths and individual
streams. The interval test checks every code point and both ends of the
gaps around each face's ranges. The decoder test compiles the production
loop with overflow checks and exercises damaged inputs with guard bytes.

`pool.py` preserves distinct starts and empty aliases. `lib/EpdFont/scripts/train.rs` takes
width and height bytes followed by the tight Noto bytes in manifest order.
It emits the 6,912-byte model followed by a length byte and a stream per
glyph. The cache key includes those input bytes and the complete trainer
source. A repeat run uses the saved result and still decodes all glyphs.
Delete the build directory to remove the model and host libraries.

`instrument.py` exposes private observations in temporary source copies.
The Files test uses real borrowed placements and the pending copy path,
with a single-face registry adapter. Gray runs the packed placement and
descriptor methods with aligned host storage. Status runs the built-in
alphabet and label placement. Job sizes and slab counts are host values.
The pointer witness appends two different codepoints with identical ink.
Merging them must fail even if pixel hashes agree. These small cases do
not replace the full screen, timing and heap comparisons at integration.

`cache.rs` reuses the core runtime fixture's allocation log. It preserves
the legacy group temporary failure, including partial success. The
single-stream test checks the remaining loans separately, including a
refusal of each request and reuse after clear. No synthetic allocation or
change to another refusal is expected. Faults run only in temporary copies.
A build error or an unrelated panic cannot pass a negative control.
