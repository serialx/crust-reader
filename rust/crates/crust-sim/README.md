# Continuous X3 shipping boot

On macOS, configure the normal host tests in `build/test`. Run these
commands from the repository root.

```sh
cmake --build build/test --target shipping_card
ctest --test-dir build/test -R '^shipping_x3_boot$' --output-on-failure
```

Or run `python3 rust/crates/crust-sim/run.py` after that build. The optional
first argument selects the output directory. CTest passes the paths of
both static libraries as two further arguments for other build trees.
Use the same Rust toolchain and Python environment as the host tests.

The native driver calls the X3 Rust constructors, cold setup, card and
clock initialization, panel start, app initialization, built-in registration,
SD font discovery and Boot navigation in one process. It stops at entry
to `xp_reader_view` before the first drawing call returns. No Home frame is
drawn. This is a single thread. It cannot reproduce the 14 loop entries
during the first Home transfer in the guest trace.

Only the archive build receives `crust_shipping`, X3 release features and
the firmware log level. The C++ driver uses native pointers and shipping
headers. It models the cold X3 path in src/main.cpp, without serial I/O,
power rails, radio hardware or persistent NVS. The time floors live in
memory. The seven fonts use the unpacked tables from builtinFonts/all.h.
Nothing reads glyph data before the stop. The activity entry log remains
visible for tracing at release log level.

## Checks and output

Each run gets a fresh sparse 2 GiB FAT32 image from the public
[x3-o0-d0-boot fixtures](x3-o0-d0-boot/README.md). The host opens only
the image. Patched SdFat handles file operations. Independent FAT reads
verify directory order, attributes, free space and final file bytes.
Missing settings must select defaults. A refused write and an exhausted
FAT must preserve the original file. Holding Up with Power must select
recovery. Its later navigation lies beyond this stop.

Two ordinary starts must have identical transcripts and bus events.
The Rust verifier compares every boundary entry against the guest trace.
Timing is printed separately. See `boot.log`, `events`, `card.img` and
the fault-case logs in the output directory. The reference bus recorder
compares rows 1–41 with the run. Rows 42–54 come from a separate controller
run with the guest splash. B2 must replace this separate check with rows
1–54 from the continuous run itself.

A trial link enumerates missing functions and data. A second link supplies
fatal tail calls and inaccessible data pages. Unsupported fields of the
application, radio and display tables get typed fatal callbacks generated
from the preprocessed headers. See `missing.txt`. An unsupported operation
inside a served callback also stops by name. Exit 86 is accepted only for
the expected stop. Separate Home and Settings width tests still require
rejection before either oversized loan. The native archive edge ends with
the pilot.
