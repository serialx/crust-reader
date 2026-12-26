# Viewer cover oracles

Run in the repository root with the pinned SDK checked out and the host
toolchain on PATH. All three tests are in the default lane.

```sh
cmake -S test -B build/sview -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build/sview --parallel 3 --target sview_oracles
ctest --test-dir build/sview -L '^default$' -R '^sview_' -j3 -V --no-tests=error
```

## Two implementations and a negative control

`frozen/` contains verbatim source slices from `c477d0915` and SDK
`91af3399f`. The live executable takes the current viewer table and Rust caller from
`prepare.py:slices`. Its [adapter](live.py) builds the current Rust publication
module, BMP header writer, allocation and file wrappers. [Live.rs](Live.rs)
connects the runtime and settings calls to the synthetic panel and record. The reference
and the planted executable read only the saved slices and test harness.
The latter mutates the source before compilation. Each suite checks the
first changed event, including the byte offset for a changed BMP write.
If a live boundary disappears, update the live build adapter. Keep the
reference and the planted faults independent of that adapter.

`compare.py SUITE REFERENCE LIVE PLANTED` takes three executable paths.
The driver reads the fields of `Case.wire` on stdin and takes a fault
number on argv (zero for normal execution). Each input starts with a new
synthetic volume. A positive ordinal fails one operation, a negative
ordinal shortens a read or write and zero ends the list. The trace records
operation order, exact accepted write bytes, final file names and bytes,
and the current and last saved mode. A file missing from the final map
is absent. Event numbers start at one and byte offsets at zero.
`result` distinguishes success (0), I/O (1) and shortage (2) before the
buffered caller converts the result to a boolean.

| Test | Independent checks in addition to event equality |
| --- | --- |
| sview_fit | Both panels, all orientations, cover on and off, fit and crop, scale capped at one, integer truncation and both binary32 crop fields. |
| sview_copy | Empty, whole and partial blocks, 2,048-byte buffer, source already at destination, root and overlay selection, ignored close failure and cleanup after failed replacement. |
| sview_convert | Fit passed to the decoder, exact top-down two-bit BMP header, palette, packed lanes and zero padding, stage boundary, malformed pixel cache, checked close and retention of a complete temporary BMP on failed replacement. |

For each main transaction the reference identifies injection points.
The runner injects each in turn and checks that the requested ordinals
actually fired. It also fails recovery, cleanup, direct row writes after
a refused staging buffer, the band retry and restoration after two
refusals. These are targeted combinations, not a Cartesian product.
A successful root publication invalidates matching cache files before
switching mode and asking for a settings save. Overlays keep the mode.
A failed settings save leaves the new in-memory mode in place.

## Boundaries

* `Driver.cpp` hosts the physical table and orientation queries. The reference
  runs the C++ fit and BMP writer. Live runs their Rust replacements.
  `Card.h` runs the HAL open and destructor bodies and SDK replacement
  and recovery on a memory volume. Tagged nothrow requests preserve the
  array initializer over dirty storage. HAL handle refusal looks like an
  open failure. The SDK backup-name length check sees a synthetic failed
  concatenation. This does not simulate the device heap or FAT internals.
* `Caller.rs` runs the extracted Rust probe, writer, cover policy, both
  screen save paths, image wrapper, pixel cache writer and invalidation
  filter. It wraps the typed result, makes the band choice per case and
  omits the firmware-only speed attribute. The allocator can refuse each
  Rust request. Refusing the mandatory row reports shortage. Refusing the
  optional 4,096-byte stage allows direct row writes.
* Probe and JPEG decode outcomes are injected at their boundaries. The
  synthetic decoder supplies levels `(x + 3*y) % 4` at the fitted size.
  Directory entries, popup and restoration services, waits and the
  settings save are probes. No JPEG codec, physical drawing, real card,
  settings serialization or sleep route runs here.
