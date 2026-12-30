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

Set `CRUST_SIM_QUICK=1` for incremental edits. This disables LTO, debug
info and optimization for the local archive. CTest uses the release build.

The probe initializes the shaping mutex before the font registry so the
mutex lives through registry teardown. The probe then mounts
the case card, samples the X3 inputs and starts the app and display. The
firmware draws the splash and Home in the same process. The archive build
alone receives `crust_shipping`, the X3 features and the firmware log
level. `kit.py` builds the C++ units and uses the same packed font and
translation generators as the firmware. `native/drawing.cpp` includes
`src/main.cpp` for its globals, runtime table and font setup. The probe
feeds the recorded navigation events. It does not run Arduino setup,
radio hardware, serial I/O, power rails or persistent NVS.

## Checks and output

Each run gets a fresh sparse FAT32 card from the public
[x3-o0-d0-boot fixtures](x3-o0-d0-boot/README.md). Patched SdFat handles
file operations. Independent reads check directory order, attributes,
free space, files and the digest of the entire final image. Missing
settings select defaults. Refusal of a write and an exhausted FAT must
preserve the file. Holding Up with Power selects recovery. The recovery
and write refusal probes end after the splash.

An external SIGKILL can discard the last buffered lines of the probe transcript.

Two ordinary starts must have identical transcripts, bus events and
replays. The Rust verifier checks the ordered setup and render entries
and the loop task separately. The chip preempts a panel transfer. The
single-threaded probe runs all those loop turns with the render lock
held before entering the render, since the bus must not reenter a live
display request. This checks both sequences and their visible effects.
It cannot prove preemption safety or the timing of a particular interrupt.

`test/reference/bus.rs` records each closed chip select. Compare the
first 81 rows and all 108, including all five refreshes. Home row 80 and
the replay of the published source must match the settled guest picture.
Withdrawal must make the source unavailable. A declined source or a
generation change during installation must leave the splash displayed.
The probe also checks null detach. The run directory holds `boot.log`,
`events`, `events.replay`, `card.img`, the fault logs and `missing.txt`.

A trial link enumerates missing functions and data. The final link adds
fatal tail calls and protected pages. The table generator gives each
unsupported field a typed stopping callback. Only expected negative
tests accept exit 86. Home owns a native-width receipt on the Mac.
The Settings negative check rejects the former narrow slot. Live Settings
records use aligned native storage. The shipping C++ units
use native pointers. On a 64-bit shipping build, each logical byte in
the display plan slab has two backing bytes to preserve 32-bit page
boundaries and descriptor indices. Keep the five pointer record sizes
in `xp-ffi/src/ui_plan.rs` in step with their device layouts.

## Settings recordings

Run a completed X3 recording against the probe from the build above.
The batch holds the chip receipts and button timings. The card directory
holds a seeded and a final image per case. The samples directory holds
each case’s busy-pin returns. Use the verified oracle image and its
measured heap budget.

```sh
python3 rust/crates/crust-sim/settings_run.py --tools "$SIM" --heap 259144 \
  --build "$ORACLE" --batch "$BATCH" --cards "$CARDS" --samples "$SAMPLES" \
  --replay x3-o0-d0-controls
```

The runner checks the receipt inventory and image, feeds the case’s
button edges and gauge percentage, then compares each chip-select
interval, refresh request, replay at a shot, file inventory and card
sector. For X3 Grid recordings such as `x3-o0-d0-display-t4`, the probe
repeats the debugger write in `test/ui_screens/fault.py`. After settings
load and any resave, it writes 4 to the live theme byte immediately
before theme reload. The runner checks that this happens exactly once.
This test input has no corresponding X3 button action.

The launch lane uses a pinned harness and a different recording layout.
Set LAUNCH to the parent of `launch/`. Each case directory holds the
lane’s `steps`, `pair.json` and `old/` output, plus `input.img`, `seed.json`,
`busy` and `manifest.json`. Verify the supplied SHA256SUMS before replay.
Omit the case name to check all 16 walks. The launch runner compares two
runs by default, including the raw panel events and replay buffers.
Use `--runs 2` with the stock runner for the same repeat check.

```sh
python3 rust/crates/crust-sim/launch_run.py --tools "$SIM" --heap 259144 \
  --build "$ORACLE" --recordings "$LAUNCH" launch/x3-o0-d0-lang
```

The lane starts with `ready`, after Home settles. Keep the guest times
of the button edges, including the recorded hold durations. Preview
uses the emulator’s real-time RTC within one minute. The probe samples
elapsed wall seconds at recorded steps for that clock while input
continues on guest time.

The native theme guard detects overlap with painting, and the dialog
callbacks check balanced model access on the single host thread.
These checks do not simulate scheduling or prove cross-task exclusion.

## Files recordings

Use a fresh stock X3 recording of empty-files and files-sort at orientation
0 in both polarities. Set FILES to the directory with the receipt batch
in `slice-p`, each case's `.busy` file, and `cards/CASE/input.img` and
`cards/CASE/card.img` copied before and after the guest run. Use the same
probe and verified oracle directory as for Settings.

```sh
python3 rust/crates/crust-sim/files_run.py --tools "$SIM" --heap 259144 \
  --build "$ORACLE" --recordings "$FILES"
```

The runner starts each case twice from the same saved input. It compares
the panel and card with the guest as for Settings, then checks that both
native runs have identical panel events and replay files. Each table row
reports the case, run number, pictures, chip-select intervals, refreshes,
ordered requests, file count, free clusters and final card SHA-256.
Use `--runs 1` for a single comparison and append case names to select a
subset. With no case names the stock batch runs the four rows above.
For other stock batches, pass the recorded names explicitly, for example
`x3-o0-d0-files-folder`, `x3-o0-d0-files-delete` or `x3-o0-d1-files-t2`.

Use a separate recording directory per lane. Add `--lane launch` for the
two file-cancel rows, or `--lane rename` for the eight Files rows in themes
0 to 3. Use names without a lane prefix. The rename lane samples the heap
immediately after each picture, before its closing mark. Those rows stop
on the keyboard. The launch rows press Back to cancel. Neither submits a
new name. The delete rows do write to the card. The comparison checks all
sectors against the recorded final image on every run.

## Broken-book recordings

Pass the recorded names to the stock Files runner. For example, with
the same directory layout as above, run the default theme in both polarities.

```sh
python3 rust/crates/crust-sim/files_run.py --tools "$SIM" --heap 259144 \
  --build "$ORACLE" --recordings "$BOOKS" x3-o0-d0-broken-book x3-o0-d1-broken-book
```

The runner also accepts suffixes `-t0`, `-t2`, `-t3` and `-t4`. Grid uses
the Settings injection. The Reader opens the nine-byte `/Broken.epub`
from the card. The shipping ZIP code rejects it and the app returns Home.
The checks include the cache directory, the state file and unused space.

The heap snapshot in the Reader logs uses the configured contiguous
budget as an upper bound for both values. It does not subtract live
allocations. The damaged book stops before layout.

## Reader pages

For the two stylesheet and two indexing recordings, use the same stock
runner. Set PAGES to the fresh recording directory and ORACLE to the
matching image. The step 71 image reports 259128 bytes in the Total
field of the memory log.

```sh
python3 rust/crates/crust-sim/files_run.py --tools "$SIM" --heap 259128 \
  --build "$ORACLE" --recordings "$PAGES" \
  x3-o0-d0-reader-stylesheets x3-o0-d1-reader-stylesheets \
  x3-o0-d0-reader-indexing x3-o0-d1-reader-indexing
```

The shipping EPUB owner creates the cache on the mounted card. The
probe passes the recorded inputs to the shipping renderer. The X3
controller uploads two overlay masks in strips for a light page.
In addition to the mono replay and wire checks, the runner compares
both masks with the shades of the emulator picture. Dark pages use
only ink and paper.

Check heap decisions against the chip log. These recordings show both
distinct stylesheets parsed above the 65536-byte gate and idle page
prewarming after the draw. The indexing fixture opens the popup by
chapter size. Keep allocation pressure, timer-dependent popups,
screenshot chords and overlapping draws on the emulator.

For the ordinary Reader, popups and bookmark status cases, use the
same stock runner. In Bash, set READER to the directory with their
recordings. This checks all 18 cases twice.

```sh
python3 rust/crates/crust-sim/files_run.py --tools "$SIM" --heap 259128 \
  --build "$ORACLE" --recordings "$READER" --runs 2 \
  x3-{o0-d0,o0-d1,o1-d0}-reader{,-popups,-status-book,-status-chapter,-status-cjk,-status-hidden}
```

The wide list owns its displayed record. The clock formatter uses the
sampled RTC. Bookmark writes use the same mounted card and temporary
file publication as the other documents. Each status row checks the
page before and after adding the bookmark. The popup case names only
the orientation and auto-turn pictures. Its light page before the
menu supplies both overlay masks through the recorded panel frame.
The case ends with the second popup open.

The stock runner also accepts all four orientations, both polarities
and the four suite themes for Reader, popups, status and draw-sd-status.
The bare case uses the group's configured theme. The other themes use
a suffix. For an R1 recording directory with a list of completed names,
set ORACLE to the corresponding image directory and run in Bash

```sh
python3 rust/crates/crust-sim/files_run.py --tools "$SIM" --heap 259128 \
  --build "$ORACLE" --recordings "$READER" --runs 2 $(cat "$READER/complete.txt")
```

The SD font cases read the mounted card. For sd-font-reader the shipping
image converter uses the same patched JPEGDEC sources as the image probe.
CMake records their directory in `image_probe/jpegdec-source.txt`. Both
the converter and decoder use the C3 scalar layout for JPEGDEC. Host
vector or wide-register decoding can change the cached image and panel
bytes. Light pages between named pictures are checked against both masks
using the recorded frames.

### Reader screenshots

For draw-reader-overlay and reader-index-failed, add `--screenshot-clock`
to the recording command below. Keep each `<case>.clock` beside its busy
samples. The plugin records the runtime callers and the independent
return value in take_screenshot. The recorder needs the C3 nm tool and
pyelftools. The Mac runner uses nm on the linked probe to check each
caller. It rejects missing, ambiguous or backward clocks.

The same button stream carries Power and Down, including simultaneous
edges. The shipping band encoder writes the BMP to the mounted card.
The runner checks its path and bytes and the order of the Fast flash,
1,000 ms simulated delay, cleanup, Half restore and source publication.
A held chord skips the ordinary idle wait. The host then advances to the
next contact or debounce deadline. The eight Viewer cases remain outside
this runner.

## Verify and replay a sealed Reader set

Run from the repository root. Set `SET` to the recording directory,
`SIM` to the candidate shipping-x3 tools and `ORACLE` to the image
used to record the set. The two early sets read72a and read73 use the
step 69 image. The sets full73, r2p74 and x74 use the step 72 image.

```sh
python3 rust/crates/crust-sim/reader_sets.py index "$SET"
python3 rust/crates/crust-sim/reader_sets.py verify "$SET"
python3 rust/crates/crust-sim/reader_sets.py run "$SET" --tools "$SIM" --build "$ORACLE" --runs 1
```

Run `index` once for a new seal and again after copying it to another
machine. It checks every byte before publishing `blocks/SET.json` beside
the set. Keep this local list with its matching SHA256SUMS. Its block
hashes are evidence only together with the seal whose digest it records.
Both `verify` and `run` check every listed file and the inventory. They
read each card block touching data and skip only confirmed zero holes.
They fall back to whole reads if uncertain. Use `--full` to force them.

One pass compares with the first sealed run. Use `--runs 2` for both
runs and their matching event streams. At the join, read every byte and
run both passes for each set:

```sh
python3 rust/crates/crust-sim/reader_sets.py run "$SET" --tools "$SIM" --build "$ORACLE" --full --runs 2
```

Keep the pinned commits in local history. For each pinned set, `run`
extracts its recording revision’s `test/` and `scripts/` once into a
temporary directory shared by the four partitions. This keeps the receipt
checks and decoders together even when a producer changes. The runner,
product sources and supplied binaries still come from the candidate.
Unpinned sets and new captures use the checkout’s recording tools.

The sealed `replay.sh` files use the checkout’s producers. Since step 73
they stop at `stale receipt source network_heap.py` for these five sets.
Use the command above to replay them with their original producers.

## Record an X3 case on the Mac

Use a fresh output directory on a volume that supports `cp -c`. Use the
same emulator identity, GDB wrapper and slot pool as the receipt runner.
The image directory must contain the matching BIN and ELF. For example,
with these paths set and the C3 objdump on PATH, run under the emulator
sandbox from the repository root.

```sh
python3 rust/crates/crust-sim/slice.py --build "$IMAGE" --out "$NEW" \
  --emulator-identity "$IDENTITY" --gdb "$GDB" --jobs 2 --slots 1 2 3 4 \
  --cases x3-o0-d0-reader-stylesheets x3-o0-d1-reader-stylesheets
```

The recorder requires one display bus GPIO read callback with one return
after the byte conversion. It uses the ELF to build a QEMU plugin for
that instruction. It saves the busy samples as `<case>.busy`, the receipt
batch in `slice-p` and the sparse images in `cards/<case>`. Keep all three
together. A twelve-case Reader sample on the MacBook used about 5.7 CPU
seconds and 6.4 MB on disk per case. The two images alone have a logical
size of 4.30 GB. Capture runs separately from the host tests.
