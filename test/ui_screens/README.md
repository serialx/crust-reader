# Emulator UI screen oracle

Scene painting now has a direct Rust entry for Rust-owned screens and a native
entry into the same renderer for retained C++ activities. Capture both parent
and candidate with the same settings and assets; keep the goldens unchanged.
This transition does not expand the historical matrix below: X4 is not a PSRAM
x4pro profile, and most nonreader orientations, online states and transient
failures still need named paired captures. Host scene tests cannot substitute
for these framebuffer and refresh comparisons.

This harness captures a declared set of CrossPoint UI states and compares every
pixel and recorded refresh transition. It uses eink-qemu button injection,
synthetic SD-card contents, and a fixed RTC. It never opens a serial device,
flashes firmware, or contacts a real access point.

Run `python3 test/ui_screens/font_progress.py capture IMAGE OUT --emulator-identity JSON --gdb GDB [--machine x4]` once per BIN (published and candidate).
Run `python3 test/ui_screens/font_progress.py compare PUBLISHED_OUT CANDIDATE_OUT` to check all eight FAST refreshes, pictures and card files.

Activity checks follow matching enter/exit logs, including returns to a parent
that does not emit another enter. Historical push/pop messages are redundant;
they must not restore the parent twice. Repeated activity names represent
separate instances, and a ROM restart clears the prior lifecycle. The retained
Clock return trace in `activity_return_trace.json` tests the former stale-name
failure without rerunning the emulator or changing a golden.

The baseline is firmware `539ebafcadd233bf11c68cdeb05c24454bdab22a`, with FreeInk
SDK `37d272d42732c31065ebed4d9cb90cef7bfa7416`. The Phase 9 evidence lives outside
the repository in `crosspoint-evidence/riir-round-2026-10/p9-o2/`.
The original schema-1 manifests are `complete-a/manifest.json` and
`complete-b/manifest.json`. The validated schema-2 generation is under
`p9-o2b/goldens-a/` and `p9-o2b/goldens-b/`: all 1,044 screenshots,
refresh sequences, and 430 startup intervals match. See `p9-o2b/comparison-final.json`.
Original provenance, timings, and raw recordings remain in `p9-o2/`.
Earlier pilot and interrupted recordings are retained as diagnostic evidence.

The settled-sleep generation is `p9-o2c/goldens-a/`. It retains every non-Sleep
record and PNG byte from `p9-o2b/goldens-a/`; only Sleep cases are recaptured
using the same archived golden firmware. `p9-o2c/frozen-a/` retains the previous
generation, and `p9-o2c/golden-diff.json` lists every regenerated case and changed
pixel/refresh digest. Use the settled generation with the current harness:
the older sleep scripts do not satisfy its completion contract.

The Library initialization generation is `p9-o2d/library-goldens-a/`. It
validates the same 430 cases and replaces only the four `library-actions`
recordings with fresh captures from the original golden firmware. The new script
waits for the fixture's first Library row and a settled panel before row input.
Both independent captures retain the original eight images and all refresh and
startup values. Source manifests and recording provenance remain intact.

The additional fixture goldens are `p9-o2d/fixtures-final-a/` and
`p9-o2d/fixtures-final-b/`, recorded from `p9-o2d/golden-final-build/`.
They use the original firmware/SDK revisions above plus the test-only entry
sources. Their 88 images, refresh records and 28 startup intervals match.
Separate Details title and Frontlight margin mutations fail pixels on both
boards and polarities. These are a separate generation from the original
430 cases; the two instrumented firmware builds are not interchangeable.

## Coverage

Every tool here with a `--machines` option takes the X3 cases by default. The emulator comparison is required
on X3 only. `--machines x3 x4` adds the X4 cases, under the same names as before,
and `--machines x4` takes them alone. Use the same option on both sides.

The current suite has 333 groups, and 331 of them have an X3 case. Clock runs only
on X3 because X4 lacks the RTC settings entry. With orientation variants the matrix has:

| Machines | Portrait cases with both polarities | Runs | Screenshots |
| --- | --- | --- | --- |
| X3 (default) | 976 | 1,450 | 3,202 |
| X3 and X4 | 1,482 | 2,154 | 4,678 |

Historical counts below describe archived generations.

`screens.json` declares each group, settings, fixture, ordered button sequence,
expected activity, and screenshot name. Groups start on independent fresh cards;
screens within a group share navigation state. The original 66 groups and 168
named states expand into 430 runs and 1,044 images. Seven fixture-entry groups
add 28 runs and 88 images; they require the local build described below.

The `home-cold-covers` group boots Lyra 3 Covers with XTC, EPUB and TXT
in that order. All three thumbnail paths are set and the cache is empty.
The capture records the startup refresh sequence through the settled Home
picture. Expect one final Home redraw for the whole batch. Older builds
can repeat that redraw depending on when the loop forwards cover updates. Compare both builds with the same harness.

The four X3 `sleep-daily-*` groups use Dalbit for both the interface and the
reader. They start with two or three recent books, public JPEG covers and the
528 × 792 RGBA overlay. Home and the Korean reader sleep twice on the same
card so the second sleep uses the converted file. Settings sleeps once.
Keep the frame before each Power press and the log of each run.

`compare.py` also checks the candidate against the decoded grayscale pixels
of published CrossPoint 2.1.0 on X3. The references cover dark
`home-cold-covers` in the four themes and the first and second sleep on the
daily Home and reader cards in both polarities. The two polarities of
`reader-index-failed` also use the CrossPoint picture. Its opening chapter has
a mismatched closing tag. The reader shows “Failed to index - invalid book”
and a Back hint in a single FAST refresh after indexing. The next screen saves
a screenshot with Power and Down. Capture compares its BMP with the panel
before the gesture. The sleep lane `sleep/x3-o0-d0-sl3-reader-index-failed`
starts sleep on the same page with a 96 by 128 transparent PNG. Its decoded
pixels are pinned to CrossPoint 2.1.0 in `lane_kit/lanes.py`.
Settings shows the firmware
version, so its reference uses the captured Settings frame under the overlay.
A false `reference_ok` fails even if both captures have the same error.

[Dalbit](fonts/Dalbit/OFL.txt) is a subset of
[Nanum Gothic Regular](https://github.com/google/fonts/tree/main/ofl/nanumgothic).
[The generator](daily_font.py) checks the source file digest and rebuilds the
five sizes. [The excerpt](fonts/Dalbit/page.txt) comes from the opening of
[운수 좋은 날](https://ko.wikisource.org/wiki/운수_좋은_날) by 현진건 (1924).
The cover images come from [the public JPEG test book](../epubs/test_jpeg_images.epub).

The `dictionary-pages` group uses 34 numbered examples. At the suite font
size the definition takes three pages in portrait and five in landscape. Four
presses reach either end. Extra presses leave the page unchanged. The original
`dictionary` group still uses one-page entries. For comparisons with captures
from before this addition, run existing groups with the earlier harness on
both builds. Capture the new group separately with the updated harness.

The `reader-status-book`, `reader-status-chapter`, `reader-status-cjk` and
`reader-status-hidden` groups add clock, progress, bookmark and RTL/CJK title
cases. See [status comparisons](../text_golden/STATUS.md) for their matrix and
required font files. Pass `--font-dir PATH` to `capture.py` for those assets;
the manifest records their hashes in `font_files`, and `assemble.py` rejects
captures with different font inputs.

Each machine runs in normal and inverted mode. EPUB reader groups run with all
four orientation settings: portrait, clockwise landscape, inverted portrait, and
counterclockwise landscape. Other activities use portrait. This follows
the [XTC session](../../rust/crates/xp-ffi/src/app/epub/xtc.rs), which forces portrait.
Sleep intentionally ignores the normal inversion setting, so some polarity
pairs have identical pixels.

The matrix includes settings and their popups, language/layout lists, keyboards,
file and library actions, EPUB menus and toolbar panels, chapters, footnotes,
bookmarks, clippings, dictionary definitions, percent selection, QR display,
end-of-book actions, XTC pages, image display, five home themes, all nine sleep
choices, custom and cover sleep images, boot, SD failure, and crash display.

Twenty-four groups close gaps that a coverage study of step 38 found. They cover
an SD font (reader, dictionary, sleep), a book with tables, the message for a
protected book, damaged XTC and image files, the XTC status bar, a GIF cover, a
menu screenshot, removing a book and opening one from Library, and an image as
sleep cover. The `overlay-*` groups sleep with an overlay image over other
screens. The `panel-*` groups run on the two other panels of these boards, see
[Special fixtures](#special-fixtures).

`files-open` opens a book from the options of a file. The loading popup then lies over
both the kept list and its options. `files-open-sd-ui-font` does the same with an SD
interface font, which loads again for each picture. The settled pictures cannot see
the popup, so compare the panel bytes too.

Five groups reach painters that no case executed in step 45.

- `percent-keypad` holds Select in "Go to %" to open the number keypad. It shows the
  opened keypad, a typed digit, the focus in the last row and Delete.
- `opds-save-failed` adds an OPDS server while the save cannot work, and shows the message
  in the footer. The fixture part `blocked:NAME` puts a folder in the place of the
  temporary file of that settings file.
- `chapters-sd-ui-font` and `xtc-chapters-sd-ui-font` open the chapter lists with an SD
  interface font, so the list saves the length of each title.
- `popup-bar-only` refuses the loading label of Home once, with the debugger. The progress
  bar then comes without a label below it. The settled picture is the normal Home, so
  compare the panel bytes too. Images before step 45 do not have the function that
  the debugger stops at.

Six groups have Indic text. No other case runs the code that joins Indic letters. The
first three open a Marathi book.

- `indic-font` has a card font whose shaping tables also fit the heap of a C3 board, at
  most 16 KB for each style. It shows the file list and two pages with joined letters in
  Devanagari, Malayalam, Tamil and Sinhala.
- `indic-large-font` has the same font with tables of a little more than 16 KB. A C3
  board can use them only from its flash slots. A refused table shows as letters that
  are not joined.
- `indic-builtin` has no card font. The built-in font has no Indic letters, so the pages
  show question-mark boxes.
- `indic-nested` has a Telugu book and a font whose lookups start each other two levels
  deep, the most that a Noto font uses. It shows the file list, a page and the word
  selection.
- `indic-deep` has the same screens and the same font with more lookups between the
  nested ones, so they use all eight levels that Crust and CrossPoint allow. A shaper that
  allows fewer levels shows letters that are not joined. The pictures are those of
  `indic-nested`. CrossPoint 2.1.0 restarts with this font, because its render stack is
  too small for eight levels. With three, four and five levels it draws the same pictures.
- `indic-list` has a file list with nine Marathi names and the font of `indic-large-font`.
  It moves down, opens the options of a file, goes Home and sleeps on the list. Each
  screen in the manifest has `shaping_loads`, the number of times the shaper prepared a
  card font. Pictures do not show this cost, about 28 ms each on X3. A screen with
  `max_shaping_loads` in `screens.json` fails in `compare.py` when the candidate has
  more. A move and an open popup allow none.

The pages of the Marathi book use the Marathi forms of the letters U+0932 and U+0936, and the card font also
draws the names of the file and the chapter. The pictures of the first four groups are as in
CrossPoint 2.1.0. Each run starts with an empty flash, so the font is copied to flash
slots first. No case restarts the board and reuses a slot.

Two groups cover the picture viewer where the picture and the screen differ in size.

- `image-large` opens a color BMP and then a black and white one. Both are larger than
  the screen, so the viewer makes them smaller. Each `Loading` step in between
  reads the first picture again, so the script waits 18 guest seconds.
- `image-cover-jpeg` sets a JPEG picture as the sleep cover and then sleeps with it.
  The firmware writes the picture to the card as `/sleep.bmp`.

`sd-font-clip` selects words with an SD font on pages whose glyphs the next page
does not have, after the idle prewarm of that next page. `capture.py` also
compares the first lines with the normal page, so a missing glyph fails the
capture itself.

`coverage.json` accounts for every `.cpp` under `src/activities`, including shared
implementation files and activities whose offline entry displays Wi-Fi selection.
The host test requires every current C++ activity source to have an inventory
entry. The same table names selected Rust screen owners after their native
owners retire; every declared source path must still exist.
This is a finite state-family matrix, not proof of every data-dependent screen or
every combination of settings. In particular:

- Wi-Fi captures empty and three-network lists, hidden SSID and password
  keyboards, failed connection and Save/Forget prompts. OPDS, Calibre, OTA, font downloads,
  clock sync, KOReader auth/sync, and plugin installation capture their offline
  gates. The [sync guards](#reader-sync-and-notes-on-loopback) also exercise
  KOReader accounts and progress against a local server.
- BLE captures the menu, enable, scan with no peers, and empty paired list.
  Pairing, mapping/learning, connected peers, and their errors need a BLE peer.
- X3/X4 do not expose USB mass storage, Home-button settings, or a detected
  frontlight panel. A test-only facade now supplies Frontlight pixels, and
  synthetic Rust catalog values supply Details pixels without a service.
  Neither fixture qualifies the missing hardware or network behavior.
  X4 does not expose the RTC settings entry.
- Dictionary lookup/index busy paints are traversed but are not separate settled
  goldens. Misses, allocation failures, corrupted caches, failed writes, every
  intermediate loading paint, and all touch/remapping paths are not exhaustively
  injected. English text, synthetic content and two Indic books define the text scope.

Use the inventory before treating a passing comparison as coverage of a new UI
path. Add a named state and repeat both complete captures when extending it.
`FIXTURE-GAPS.md` expands every declared gap and proposes the smallest relevant
service, capability, timing or fault fixture for later work.

## Prerequisites and build

Use Python 3.9+ and Pillow for comparison. Setup and capture use the Python
standard library. Install the latest release of eink-qemu on Apple silicon
macOS or on ARM64 or x86-64 glibc Linux. On Intel macOS, pass
`--version 0.9.3`, the last release with Intel macOS archives. The
[OPDS transfer test](#opds-transfers-on-a-loopback-server) requires
0.10.1 or later and cannot use that release.
Run this from the repository root with a fresh output directory:

```sh
EMULATOR_DIR=/path/to/emulator
python3 test/ui_screens/setup_emulator.py --out "$EMULATOR_DIR"
```

The installer uses the GitHub latest release API. Pass `--version 0.9.1` to
repeat an older release. It verifies the CLI and QEMU archives against the
SHA-256 file from that same release before unpacking. This detects corrupted
or mismatched downloads and trusts the publisher and GitHub to serve the
correct checksum file and assets. An attacker who can replace both can
publish matching checksums.

Install a C compiler, pkg-config and GLib development files to build the
wire observer from `test/panel_reference/wire.c` using the release's QEMU
plugin header. The QEMU archive supplies the ESP32-C3 ROM and the upstream
GPL-2.0-or-later heaptrace plugin. The panel reference workflow uses its own
[heap receipt patch](../panel_reference/heaptrace.patch). The macOS release
also needs the Homebrew runtime libraries `libpng pixman libslirp glib
libgcrypt sdl2-compat libx11`. On Linux, provide the GLib, pixman, SDL2,
libslirp, libgcrypt and libpng runtime libraries. Setup checks that both
executables can start.

Pass `"$EMULATOR_DIR/emulator-identity.json"` to both parent and candidate
captures. It records the release, absolute paths, versions and checksums.
Capture verifies both executable hashes. Comparison checks that both sides use
the same executable hashes and versions. For identities created by setup it
also checks the release and the archive, ROM and plugin hashes.

The historical screen recordings used the executables below.

| Executable | SHA-256 |
| --- | --- |
| eink-qemu 0.9.1, source `133cc53021735c5b48558f72a0a3fc2b4ab92887` | `af12104e0fcd1c9ee22fd7e1db5c9085cde212f50843975cbcb5973a15fa91f7` |
| QEMU 11.1.2, `v11.1.2-304-gcae7e68ef0` | `7b3d85928d792b1a64adcd550f378a34297c2b30516fb7b50586872ee058bad9` |

The [tracked `ui_oracle` profile](../../platformio.ini#L974) extends `default`
with the full matrix fixtures and SSD1677 refresh logging. It detects X3/X4
at runtime. Settings, About and Boot show the fixed version string from the
reference captures. Keep that value when comparing images. Check that
`platformio.local.ini` does not override the profile.

Build `default` first on macOS to populate the Arduino framework cache.
Its temporary sketch lacks the firmware HAL dependencies used by the
oracle header. Use check builds on both sides for reproducible bytes.

```sh
export PATH="$HOME/.platformio/penv/bin:$PATH"
CRUST_CHECK_BUILD=1 pio run --disable-auto-clean -e default -j 6
CRUST_CHECK_BUILD=1 pio run --disable-auto-clean -e ui_oracle -j 6
```

The build directory must contain `firmware.bin`, `firmware.elf`, `bootloader.bin`,
and `partitions.bin`. Boot, SD error, Crash and `wifi-populated` need PlatformIO's
RISC-V GDB. Use `capture.py --gdb` to select another GDB with Python support.
This logging build is for pixels and refresh policy, not performance equivalence
with a release build.

### Local activity-entry fixtures

Only `ui_oracle` compiles [the selector](firmware/UiOracleEntry.cpp) and
[update fixture](../ui_updates/UiUpdateOracle.cpp). Its
[override header](firmware/UiOracleOverride.h) supplies the frontlight stub.
The [update build hook](../ui_updates/oracle_flags.py) allows access to
private fields to stage canned states without real downloads, writes or
cache deletion. For [byte comparisons](../../.agents/rules/testing-debugging.md#firmware-identical-builds),
compare the BIN and ELF of each profile separately.

The guarded call at the end of `setup()` invokes the test source. No selector
file means normal routing. The harness stages `/.crosspoint/ui-oracle-case.txt`
with an exact selector of at most 31 bytes, without a newline. Unknown, empty,
oversized or unreadable values log an error and preserve normal routing.

The `fixture-wifi-save`, `fixture-wifi-save-long` and `fixture-wifi-forget` groups
keep the real navigation, keyboard, Wi-Fi owner and prompt rendering. Save's
selector overrides only the physical connection-status result to connected;
the emulator's open AP does not provide the encrypted-network workflow being
tested. The long case enters a maximum-length 32-byte SSID. Forget stages a
public saved credential for SSID `1` and uses the normal failed hidden-connection
path. Both choices of each prompt are captured. These cases prove pixels and
input routing, not Wi-Fi connectivity. The status hook is compiled only under
`CROSSPOINT_UI_ORACLE`; absent/other selectors retain the actual status.

Details uses the real activity and its public `DetailsSpec`: plain and HTML
descriptions, placeholder and synthetic PNG covers, More, confirm and cancel.
Frontlight uses the real panel and physical-button handling. The forced-include
header replaces only the firmware `Frontlight` macro with an inert facade;
it supplies mono/warm capabilities and bounded brightness/on state without SDK
or bus calls. The fixture waits for the existing Home-painted predicate before
pushing the sheet, so its uncovered area retains the real Home screen. Touch
tiles, warmth gestures, slide switches, and real hardware remain outside this
fixture. `FixtureTest.cpp` is a host check and is excluded from the local firmware
source filter.

The additional goldens must come from the original firmware `539ebafc` and SDK
`37d272d4`, rebuilt with these same fixture sources and guarded setup call.
Keep that instrumented build's artifacts and hashes separate from the original
unmodified build. Do not combine unlike firmware artifacts into one manifest or
stamp old captures with new source hashes. Compare new fixture groups using
their own freshly recorded pair; use the retained original-generation harness
and golden manifest for existing captures until those are explicitly recaptured.

```sh
python3 test/ui_screens/capture.py --build FIXTURE_BUILD \
  --emulator-identity EMULATOR_JSON --out NEW_FIXTURE_CAPTURE --orientations 0 \
  --groups fixture-details-plain fixture-details-html fixture-details-cover \
  fixture-frontlight-mono fixture-frontlight-warm fixture-unknown fixture-oversized
```

All ordinary recording checks still apply: exact inputs, activity, every RGB
pixel, ordered API/controller refreshes, panel counts and startup intervals.
The rejection cases assert Home plus the rejection log. The cover case also
requires the PNG decode-completion log; Frontlight requires Home entry before
the panel is captured. To test sensitivity,
change one line in an activity's pixel-producing code in a separate scratch
build and require the corresponding fixture comparison to fail.

### Serial control state

`capture.py` cannot see a reader that serial control calls busy without end: the picture is right, and only
STATE and PRESS show the fault. [control_state.py](control_state.py) runs a `device_control` build, leaves
"End of book" for the last page in an EPUB and an XTC book, and then asks for STATE and turns the page over
serial. It exits 1 if a settled reader reports busy, if the press is refused or if the place is wrong. Hold one
emulator slot for each of `--jobs`. Each STATE also has a picture and a heap reading in the run folder.

```sh
python3 test/ui_screens/control_state.py .pio/build/device_control \
  --emulator-identity EMULATOR_JSON --out OUT
```

[serial_screenshot.py](serial_screenshot.py) uses one emulator slot and a FIFO to compare
the firmware’s portrait screenshot with the panel before any further input. Use either
a `device_control` or `ui_oracle` build. For a later screen in a group, add `--screen ID`.

```sh
python3 test/ui_screens/serial_screenshot.py --build .pio/build/device_control \
  --emulator-identity EMULATOR_JSON --group reader-index-failed
```

## Planning a step

Run [select_cases.py](select_cases.py) in the checkout that will capture both sides.
Keep the plan, the harness revision and the inputs together. Use the previous
step's candidate records when that image is now the parent. Include stock,
supplement, exercise and lane records. Pass each recorded ELF to
[core_set.py](core_set.py) so it can match the image hashes.

```sh
python3 test/ui_screens/select_cases.py PARENT CANDIDATE 71 --mapped --machines x3
python3 test/ui_screens/core_set.py reach PARENT CANDIDATE RECORDS LANES \
  --elf UI/firmware.elf --elf SLEEP/firmware.elf --elf LOOP/firmware.elf > REACH
python3 test/ui_screens/select_cases.py PARENT CANDIDATE 71 \
  --reach REACH --costs COSTS --wanted WANTED > PLAN
python3 test/ui_screens/select_cases.py BASE_RELEASE CANDIDATE 71 --full RC --sd-ui SD_UI.json
```

Use the actual revisions and step number. COSTS is a tab-separated table with
the header `case` and `seconds`. Give one nonnegative cost per recorded case.
Use the CPU seconds of its first candidate run, including all parts.
WANTED is an optional file with one case ID per line from the unit hand-backs
and batch card. Include any required X4 and Calibre bar cases there.
The selector reports wanted cases already in an earlier section.

A step has six disjoint sections. Run every ID once with its required
observations and repeats.

- `guard` holds the [guards](guards.json) and the cold SD checks for reader,
  list and sleep changes.
- `core` and `lane` hold the [coverage core set](#coverage-core-set) and the
  [lane cases](#lane-cases).
- `paired` holds all 33 X3 pairs on every step.
- `wanted` adds the remaining card cases.
- `cover` adds one witness per changed function and group wherever a recorded
  case of that group ran the function. A stock group uses its screen ID.
  A supplement uses its family prefix. The selector reuses any case already
  in the plan, then takes the cheapest, breaking ties by case ID. It visits
  functions in name order. After covering the groups it fills each function
  to three distinct cases where possible. Repeats and parts count once.

The selector names functions with no recorded witness as `unreached`.
It lists records outside the current paired inventory separately. Use exact
case IDs as recording labels. Run the candidate check below after capture.
The parent records can miss new functions, lines and paths.

Source changes need REACH and COSTS. For a data or script change without
a reach table the selector reports the gap and keeps the fixed sections.
Maps from both revisions and the planning checkout explain unknown or
shared paths. Each `# mapped: GROUP N` note gives the number of cases in
that group on the planned machines. A group with no case there gets a
separate note. These notes add no cases.

Use `--mapped` in a unit to print just the reason, machines and group notes.
It needs the step argument but uses neither the step number nor any recordings or sets.

The full matrix runs before each release or RC with `--full REASON`.
Its `reachable` section includes every inventory case outside the guards.
Reconcile results against the plan.

The base sections and full inventory default to X3. Use `--machines x3 x4`
for both. The card and recorded witnesses can add individual X4 and bar
cases to an X3 step. Add `--x4-guards` to include every X4 guard in a step
without expanding the X3 core or lane set. A guard also requested by the
card or coverage appears once. These counts precede removal of overlaps.

| Planned from | X3 (default) | X3 and X4 |
| --- | --- | --- |
| Inventory, all of it under `--full` | 2,157 | 3,532 |
| Guards, in every plan | 66 | 85 |
| Core set | 508 | 1,376 |
| Lane set | 60 | 60 |

For X3 qualification, `--sd-ui` writes the separate SD font supplement.
Use its `groups` in place of the stock groups and capture only its 115
`cases`, stripping the `sdui/` prefix for capture.py. Keep the original
group order for the startup check. Stock covers both chapter lists in
both polarities. The extra light XTC case keeps a third execution of
three chapter functions in the release recording.

A line `# runner: SCRIPT for the next N` names the script that captures the next
N IDs. IDs without such a line belong to `capture.py`.

- For unprefixed IDs use [capture and compare](#capture-and-compare).
  For example, `x3-o0-d0-transfer-t4` means
  `--machines x3 --orientations 0 --dark 0 --groups transfer --themes 4`.
  Without a theme suffix omit `--themes`. Keep additional captures.
- For the OPDS guards run [the transfer script](#opds-transfers-on-a-loopback-server)
  on both builds with the same `--slot N --port 18739`. Run
  `--dark 0 --machines x3 --cases book cancel` in a fresh directory. If the plan has
  X4 cases, also run `--dark 0 --machines x4 --cases book` in another one.
  Keep both count checks enabled.
- For `sync/` guards use [the sync runner](#reader-sync-and-notes-on-loopback).
- Run the remaining prefixed guards with [guard_pair.py](guard_pair.py).
  Use each timeout, wake and web ID in turn. Pass the two build directories
  and a fresh output directory. The web action requires the GDB path.
  Follow the [emulator rules](../../.agents/rules/testing-debugging.md#emulator-comparison)
  before starting any capture. The runner traces every allocation, takes one
  pair and repeats a web action when its heap has a rise. Pass `--record` in the unit tier
  and in a join, `--release` before a release or RC and `--heap-shift` for
  an explained constant heap change. Pass `--slot N` with the reserved slot,
  so that parallel web actions use different host ports.
- Run the `web/*-calibre-bar` pairs that the plan names with the same script. They send a book to Calibre
  and stop at 0 %, 40 % and 80 %. A release plan lists the bars in a comment. A step lists the selected IDs in its sections.
- Run `python3 test/ui_screens/calibre_window.py PUBLISHED_BIN CANDIDATE_BIN EMULATOR_JSON OUT` for X4 UC8279.
  It compares the server and nine updates with CrossPoint 2.1.0 and checks that changing one window byte fails.

```sh
python3 test/ui_screens/guard_pair.py wake/x4-o0-d0-auto-xtc PARENT_BUILD CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --out OUT
python3 test/ui_screens/guard_pair.py web/x3-transfer-abort-chunk PARENT_BUILD CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --out WEB_OUT --gdb GDB
```

The pair runner checks shots, activities, wire and action outcomes.
It judges both `heap.json` files with `network_heap.py`, writes
`heap-verdict.json` and exits 1 for a strict difference or a heap rise. Wake also compares SD commands
in order and the progress, recent and state files. Web checks aborted PUT
cleanup, chunked PUT and POST refusal and file absence. Keep the original
pair when an exit varies.

For a `CRUST_CHECK_BUILD=1` image, run the guard with a Python that has
`pyelftools`, such as PlatformIO's Python. The guard verifies the image
checksum, image hash and loaded-section hash using
[the build script](../../scripts/git_branch.py). For `--trace`, eink-qemu
0.12.0 checks the hash of the entire ELF. The guard puts that hash in a
temporary copy of the application descriptor and recomputes the checksum
and image hash. The original BIN and ELF stay unchanged. Ordinary builds
go directly to the emulator. A missing allocation trace fails the guard.

`core_set.py attach` records the BIN and ELF hashes at launch. For check
builds the trace record names the temporary BIN hash and the original ELF
hash. Use these records with `unreached`, which matches the ELF. Keep them
separate from the single-image recordings for `derive`.

Other prefixed IDs refer to the [integration kit](#lane-cases). For example,
`wake/x4-o0-d0-key-epub` selects manual EPUB restart on X4 normal,
`update/x3-o0-d1-recovery` selects inverted X3 recovery and
`web/x4-calibre-split5` names a particular split-request workload.
Use the retained launch, update, sleep, wake, park, return, rename,
custom sleep, plugin, OPDS search, clock and web fixtures for these.
They can require separate instrumented images. Inventory new supplements
before selecting. Report unavailable fixtures and missing probes as gaps.

### Coverage core set

[core_set.json](core_set.json) supplies the stock cases for every step. [core_set.py](core_set.py) records which code each capture.py
case executes on one `ui_oracle` image with a small QEMU plugin
([coverage.c](coverage.c)) and picks cases by new coverage per second until:

- each function that any case executes runs in at least three chosen cases,
  or in as many as the matrix has;
- each 16-byte code block that any case executes runs in at least one;
- each group has at least one case on each board that it supports.

`derive` first reaches these goals with the X3 cases alone, for all that X3 executes,
and then adds X4 cases for the rest. The selector takes the part of the planned
machines. It refuses a set that lacks a group on one of them, and it does not ask for X4
in an X3 plan. A recording of X3 alone is enough: the X4 cases are then `unmeasured`, so an X3
plan does not have them and a plan with X4 has them all.

The step 76 set uses the `ui_oracle` image of `448c9e209`. All 1,623 X3 cases
ran on one Mac mini with the BIN, ELF and emulator identity in
[core_set.json](core_set.json). The 508 chosen cases cover all 98,038 blocks
and 11,522 functions executed by the matrix. They took 27.9 % of the recorded time.
All 868 X4 cases are `unmeasured` and run when X4 is requested.

The file keeps the step, revision, image hashes and emulator identity of the
recording, a digest of each group and the counts.

**What is weaker.** The set repeats code, not states. A fault that needs a rare
combination of theme, orientation, polarity and data, and no other code block,
can pass a step. “Executed” means that QEMU translated the instruction to run
it. It does not mean that a check looked at the result. The prefixed supplement
families have their own short list, the [lane cases](#lane-cases). Release and RC
qualification runs the full matrix.

**Record and derive.** Derive the sets from the recordings of the last
qualified release. If you make a recording just for this purpose, use
the image of that release. The recording
is one run of the capture.py matrix, on X3 unless `--machines` names X4. Keep the records folder (about 60 MB)
until the next recording.

```sh
python3 test/ui_screens/core_set.py record --build BUILD --emulator-identity EMULATOR_JSON --out OUT --jobs 4
python3 test/ui_screens/core_set.py derive OUT/records --elf BUILD/firmware.elf \
  --emulator-identity EMULATOR_JSON --step 76 --revision COMMIT
```

- The selector refuses a set that is more than eight steps older than the
  planned step. Then make a new recording.
- When the case matrix changes, the selector and `test_core_set.py` refuse the
  set. Run only `derive` again with the same records, step and revision. It
  drops retired cases. New and changed groups have no usable record, so all
  their cases enter the set (`unmeasured`) until they have a record. To measure
  only the new cases, run `record --plan` with a file of their names on the image
  of the same recording, and pass both record folders to `derive`.
- To share the work between machines, give each one a `--plan` file with a part
  of the case names and pass all record folders to `derive`.

**Changed code that no case executes.** `record --plan` captures exactly the
unprefixed cases of a plan, with their coverage. Its output is an ordinary
capture for `compare.py`, so the candidate side needs no second run. For the
parent side add `--no-coverage`, or use stored captures of the same cases.

```sh
python3 test/ui_screens/select_cases.py PARENT CANDIDATE 71 --reach REACH --costs COSTS --wanted WANTED > PLAN
python3 test/ui_screens/core_set.py record --plan PLAN --build PARENT_BUILD --no-coverage \
  --emulator-identity EMULATOR_JSON --out BEFORE
python3 test/ui_screens/core_set.py record --plan PLAN --build CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --out AFTER
python3 test/ui_screens/compare.py BEFORE AFTER --json RESULT
python3 test/ui_screens/core_set.py attach --emulator-identity EMULATOR_JSON --records AFTER/records \
  --label wake/x4-o0-d0-auto-xtc -- test/ui_screens/guard_pair.py wake/x4-o0-d0-auto-xtc PARENT_BUILD CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --out WAKE_OUT
python3 test/ui_screens/core_set.py unreached PARENT CANDIDATE AFTER/records \
  --elf CANDIDATE_BUILD/firmware.elf --plan PLAN --named NAMED
```

`attach` runs any other Python capture script, such as the guard and supplement
runners, and records each emulator run that it starts. For lane cases that ran on
another image of the same commit, repeat `--elf` with the ELF of that image. Their
functions are found by name. Records of all other images are ignored. `unreached` takes the changed lines from `git diff -U0` between the
two commits, submodules included, and finds the functions that contain them in
the DWARF line table of the candidate image. Build that image from the candidate
commit. The command exits 1 while one of these functions is neither executed nor
named, and prints its changed lines. For each one add a case that reaches it, or
add a `PATTERN<TAB>REASON` line to `NAMED` and copy that file to the hand-back. In
a pattern only `*` is special. A line that matches nothing also fails. The RISC-V
toolchain must be on PATH or in `~/.platformio/packages`. The recorder adds no
measurable time, and this check takes a few seconds, so a unit can do this too.

The earlier check compared machine code. It listed unchanged functions, because
the compiler numbers its shared fragments anew in each build. For step 38 it gave
1,821 names, and only 20 of them contain a changed line.

The list has limits.

- An inlined function counts as part of each caller, so its line can list several
  callers. An unexecuted branch inside an executed function is not listed.
- After a pure deletion the two lines around it count as changed. If neither has
  code in the function, the deletion is not listed. A function that is gone from
  the image is not listed either.
- Only lines in Git count. A change of a build flag, a generated file, a constant
  table or the compiler can change code without a line in this list.

### Settings files

[settings_pair.py](settings_pair.py) starts an image with an old, damaged, missing
or out-of-range `settings.json` and walks through the settings. It also runs
groups of `screens.json`. For each case it keeps the pictures, the panel bytes,
`settings.json` from the card and heap marks, and compares two such runs.

### Remaining X3 coverage gaps

[unreached.tsv](unreached.tsv) keeps the 308 original REL9 entries in report
order. Filter the last column for `open,` to get the 143 remaining test gaps.
A lists 201 input paths. B lists 62 faults. C lists 35 paths outside X3.
D lists 10 candidates for removal review. Their 408 bytes are symbol sizes in
`default`. Any saving needs a separate build and measurement.

The new cases reached 96 entries. Of the 29 B entries with a named host test,
five also ran on X3 and 24 have host evidence alone. A hit requires an executed
block in the relevant function body. For paired theme destructors the missing
body is the two-byte non-deleting copy. Running the deleting copy earns no
credit. For `__tcf_0` only the credential store copy belongs to the source row.
The source locations refer to the REL9 image.

For `sleep-compact`, GDB refuses one 32 KiB PNG window to exercise recovery.
For `sleep-copy-refused` it keeps refusing those requests until the guest
reports that it omitted the overlay. Capture requires the memory refusal
message within the shot interval and the exact X3 default sleep picture in
both polarities. The separate `sl3-oom` supplement still checks a successful
retry. Use a Python-enabled RISC-V GDB for these cases.

### Lane cases

The prefixed supplement families (launch, update, sleep, wake, web and the
others) are captured by other runners, so the core set cannot hold them.
[lane_set.json](lane_set.json) lists 60 supplement cases for every step.
Cases already in the guards run there. The step 76 recording used the same
`ui_oracle` image of `448c9e209` and its sleep and loopback variants.
The 60 cases reach all 2,009 additional functions in the main image that
the 534 X3 cases in 17 families reached beyond the capture.py matrix.
The file keeps the functions that each case adds and a digest of each family.

The 214 wake cases keep `overlay-missing` in light mode and `mode7` in
dark mode on X3. The two actions use the same prepared card and steps.
X4 keeps both actions in both polarities.

**What is weaker.** The list counts functions once, not three times, and no code
blocks. A family absent from the recording has no lane case. Include required
cases in the batch card.

**Runners.** The selector prints the runner of each case.

| Cases | Runner |
| --- | --- |
| `timeout/`, `web/x3-transfer-abort-chunk`, `wake/x4-o0-d0-auto-xtc` | [guard_pair.py](guard_pair.py) |
| `opds/` without `-search` | [opds_download.py](opds_download.py) |
| `service/` | [plugin_service.py](plugin_service.py) |
| `sync/` | [sync_lane.py](sync_lane.py) |
| all others | [lanes.py](lane_kit/lanes.py) of the integration kit |

The [lane kit](lane_kit/README.md) builds two more images of the same commit.
One records the panel log through sleep. The other uses loopback for its
plugin hub and clock. Build both sides with the same kit.

**Additional X3 pairs.** The selector prints a `[paired]` section outside
the recorded lane set. The `paired` rows of [coverage.json](coverage.json)
list the cases. Every step and release includes all 33 on X3.
Run each ID with [guard_pair.py](guard_pair.py) and both plain `ui_oracle`
build folders, including their bootloader and partition files. Use Python
with pyelftools and give each concurrent pair a separate emulator slot.

```sh
python3 test/ui_screens/guard_pair.py exercise/x3-font-download-refused PARENT CANDIDATE \
  --emulator-identity IDENTITY.json --slot 1 --gdb GDB --out NEW_FOLDER --record
```

The five [Settings pairs](settings_pairs.py) also compare the final card files.
`x3-text-spacing-choose` saves +30% and reopens Layout.
`x3-dictionary-choose` reads the saved Oracle name before clearing it.
`x3-transfer-dictionary` posts the folder index and opens Reader after Back.
`x3-transfer-ui-font` compares Home before and after the server restarts
the board. `x3-font-download-update` uses GDB and a loopback relay
to add the public 14 pt file to the active NotoSans family. This last case
runs the font restore routine. Prefix each ID with `exercise/`.

The ten `exercise/x3-picture-*` pairs follow Home into Settings, the Display
section, its sleep value popup, a changed highlight and each Back step.
The other branch opens the Language picker and returns to General.
Each pair starts fresh and takes Power+Down only at its named stop so that
earlier screenshot feedback cannot change the source. Pass `--gdb` as above.
At screenshot entry GDB reads whether the renderer has a displayed source
and records it in `source.json`. The pair requires that source, a single BMP
matching the panel before the gesture, and the same picture after feedback.

[exercise.py](exercise.py) serves a font manifest and an invalid font, or a
release with no firmware asset, on loopback. The lane image leaves both
production URLs in place. GDB checks the original URL and redirects it in
guest memory only. QEMU allows only the forwarded fixture service. These
pairs cover the responses and screen changes. They do not test public
servers, TLS or firmware writes. The SD cases cancel at confirmation and
capture screenshot feedback on the error screen.

Three pairs delete the active test font through the web server, rotate
an oversized offline queue and make a queue write return zero. The last
case uses GDB. The web case starts and ends at Home on the X3 band path.
Four offline pairs use generated books. `exercise/x3-epub-progress-kept`
and `exercise/x3-xtc-progress-kept` verify that the opening page leaves a
one-byte `progress.bin` intact. `exercise/x3-xtc-gray-full` turns
between two 528 × 792 grayscale pages. `exercise/x3-epub-png-cover` waits
for Home to make a BMP thumbnail from a PNG cover in a recent EPUB.
Use `--record` for unit checks. Omit it for the batch heap judgement.

In the staged kit, `python3 web.py OUT x3-calibre-held3` runs one reference
and one candidate. Use `--sides 4` for three references and one candidate.
Odd counts run only references. The kit's `REFONLY` mode defaults to one
and allows `--sides 3`. The output directory name has no effect.

**Derive again.** Record each supplement case under its case ID: the kit does this
with `--records`, for the other runners use `attach` with the ID as label. Record the capture.py cases of the same commit too. A case that
runs on another image needs the ELF of that image. Name the `ui_oracle` ELF first.

```sh
python3 test/ui_screens/lane_kit/lanes.py run --repo . --ui UI --sleep SLEEP --loop LOOP --out OUT --records LANES CASE...
python3 test/ui_screens/core_set.py attach --emulator-identity EMULATOR_JSON --records LANES \
  --label timeout/x3-o0-d0-down -- test/ui_screens/guard_pair.py timeout/x3-o0-d0-down ...
python3 test/ui_screens/core_set.py derive-lanes RECORDS LANES --elf UI/firmware.elf \
  --elf SLEEP/firmware.elf --elf LOOP/firmware.elf --step 76 --revision COMMIT
```

The selector refuses the list when it is more than eight steps old, when a
supplement family has other cases than before, or when a listed case is gone.
`test_core_set.py` checks the same without the age. Never edit the list by hand.

### Build inputs and exclusions

The planner adds the current [coverage map](coverage.json) to both Git
maps. Its `modules` entries keep caller evidence for shared and retired
paths. A trailing `*` names a group prefix, a trailing `/` names a
supplement family and `full` marks a shared input. The paths are exact, so
a new module file still needs review. Module references to `app/` are
relative to `rust/crates/xp-ffi/src/`. A shared input and an unknown path
are separate reasons for the core set.

[The host-only list](select_cases.py) suppresses the unknown-path
diagnostic and lifts the requirement for reach and cost tables. It cannot
subtract guards, coverage witnesses or required host checks.

Under `test/`, only sources named by the firmware build or included
directly or indirectly by firmware sources need the tables. This includes
the oracle inputs, `test/ui_screens/firmware/` and the paths checked by
[test_reach.py](test_reach.py). For example, [sdfont.rs](../../rust/crates/xp-ffi/src/sdfont.rs#L2)
lines 2–3 includes `test/sdfont_legacy/load.rs` without a guard.
Other test paths can still appear as unknown or shared inputs.

These rules assume the checked-in build and the
[documented oracle profile](#local-activity-entry-fixtures). Review any
additional local scripts, includes and external runner fixtures separately.

- Root, docs, .agents and scripts Markdown files are outside the native
  source filter and build hooks in [platformio.ini](../../platformio.ini#L11)
  lines 11, 146–164, 838–840, 861–863, 884–886, 908–911 and 976–986.
  [HTML generation](../../scripts/build_html.py#L16)
  lines 16–19 and 204–212 takes web assets from src. The
  [translation scan](../../scripts/gen_i18n.py#L284) lines 284–301 takes
  C, C++, headers and Rust under src, lib and rust/crates. It can read
  Rust tests even when Cargo excludes them. Keep files with `STR_*`
  references in scope because [the firmware build](../../scripts/build_rust.py#L157)
  uses the keys to strip unused translations. A new reference can retain a translation. Compare fixed version text
  because [git_branch.py](../../scripts/git_branch.py#L54) reads Git metadata.
- For an unmapped Rust path under `rust/crates/*/src/`, the selector checks
  both revisions in which the file exists. It skips `tests.rs` and Rust
  files below its `tests/` directory only for the ordinary
  `#[cfg(test)]` followed by `mod tests;` (including a visibility qualifier)
  and only without a `STR_*` token in the changed file. A feature guard
  alone does not qualify. [The reach test](test_reach.py) also walks
  firmware modules through the ratchet to catch a second inclusion.
- The Files probes in `test/files1/` and the two border checks in
  `test/files_border/` and `test/settings_border/` with `test/family_border.py`
  run on the host. The same holds for [the ratchet](../../scripts/idiom_ratchet.py)
  and [its counts](../../scripts/idiom.lock). These check sources and results
  independently of firmware compilation and emulator capture.
- Only the named host suites and individual test files qualify.
  [The unit-tests target](../../scripts/register_unit_tests_target.py#L18)
  invokes CMake separately. [build_rust.py](../../scripts/build_rust.py#L44)
  lines 44–95, 133, 173 and 187 compile the locked xp-ffi library and
  add its include directory. The [workspace](../../rust/Cargo.toml#L2)
  and [xp-ffi](../../rust/crates/xp-ffi/Cargo.toml#L12) lines 12–18 select
  library dependencies. References into test/ in
  [xp-core](../../rust/crates/xp-core/Cargo.toml#L31),
  [xp-ui](../../rust/crates/xp-ui/Cargo.toml#L21) and
  [xp-ffi](../../rust/crates/xp-ffi/Cargo.toml#L54) are example or test
  targets. The additional includes in [usb.rs](../../rust/crates/xp-ffi/src/app/usb.rs#L342),
  [mod.rs](../../rust/crates/xp-ffi/src/app/mod.rs#L2300) and
  [xp_app.h](../../rust/crates/xp-ffi/include/xp_app.h#L406) require host flags.
  The build scripts read [translation inputs](../../rust/crates/xp-core/build.rs#L6)
  and [ABI sources](../../rust/crates/xp-ffi/build.rs#L143).
- The oracle includes UiUpdateOracle.cpp and oracle_flags.py from
  test/ui_updates. Keep both, all of test/ui_screens and test/panel_reference,
  the capture driver, and [card fixture inputs](fixtures.py#L164) at lines
  164, 591, 608 and 615 in scope. This includes the generated device fixtures,
  image corpus and XTC generator.
- [gate.py](../../scripts/gate.py#L213) invokes PlatformIO and
  [runs captures](../../scripts/gate.py#L350) on a snapshot. The source
  filter, build hooks and capture scripts do not read the gate driver.
  The named size and comparison tools inspect artifacts independently.
  [rust_speed.py](../../scripts/rust_speed.py#L83) checks generated attributes
  separately. Edits to production Rust still count. The hook list above
  excludes those tools. In contrast, build_rust.py lines 46–48 import
  rust_display_features and rust_sysroot, so a general scripts exemption
  would be unsafe.
- The port locks and policy.txt affect which results the gate accepts.
  [check_rust_ports_build.py](../../scripts/check_rust_ports_build.py#L53)
  lines 53–77 attach them to the checker and order it before linking.
  [check_rust_ports.py](../../scripts/check_rust_ports.py#L748) lines
  748 and 791–816 compare the observed calls and slots with those rules.
  Keep the port gate. Cargo.lock remains a compiler input.

Run `python3 -m unittest discover -s test/ui_screens -p test_reach.py`
when adding a build reader or fixture. The tests check declared targets,
source references, feature guards and known fixture inputs. Review dynamic
paths by hand and remove any newly consumed path from the exclusions.

## Capture and compare

Follow [case selection](../../.agents/rules/testing-debugging.md#case-selection)
for focused, step and release runs. Record the case names, exact selectors,
coverage gaps, repeats and baseline. For a slice run capture.py in both
trees and compare.py with identical selectors, in separate output directories.
Group by compatible selectors and check that every planned case appears.
Explicit themes replace the built-in selection. Some ordinary runs include
extra theme cases. Keep those results. Supplement the stock oracle with raw
wire, ordered file effects and paired heap where required.

The `reader-sync` group uses the same synthetic KOReader account as
`koreader-auth` to expose the Sync menu entry and reach the offline Wi-Fi gate.
The full matrix requires the activity-entry environment above; the
refresh-only build lacks the entry hooks for the 138 `fixture-*` groups.
Set `CAPTURE_DIR` to a directory outside the repository. The two capture
subdirectories must be fresh:

```sh
CAPTURE_DIR=/path/to/captures
python3 test/ui_screens/matrix.py --build .pio/build/ui_oracle \
  --emulator-identity "$EMULATOR_DIR/emulator-identity.json" \
  --out "$CAPTURE_DIR/full-a" --jobs 3
python3 test/ui_screens/matrix.py --build .pio/build/ui_oracle \
  --emulator-identity "$EMULATOR_DIR/emulator-identity.json" \
  --out "$CAPTURE_DIR/full-b" --jobs 3
python3 test/ui_screens/compare.py "$CAPTURE_DIR/full-a" \
  "$CAPTURE_DIR/full-b" --json "$CAPTURE_DIR/comparison.json"
python3 -m unittest discover -s test/ui_screens -v
```

For the parent side of a unit pair use `gate_store.py capture` in place of
capture.py when the store has the case. It takes the same selection, reuses the stored captures of the
same image, harness and fixtures and writes the same output. See
[the store](../../scripts/gate.md#the-store) for its key, for the groups that
it never stores and for repeats, which need `--fresh`.

For a focused unit pair that needs wire and heap marks at each screen,
use [receipts.py](receipts.py) with Python 3.11 or later, Pillow and pyelftools.
Set `OLD` and `NEW` to ui_oracle build directories, `EMU` to the emulator
identity JSON and `GDB` to the debugger or its wrapper. Use new output paths.

```sh
python3 test/ui_screens/receipts.py parent --build "$OLD" --emulator-identity "$EMU" --gdb "$GDB" \
  --out "$CAPTURE_DIR/base" --cases x3-o0-d0-files x3-o0-d0-indic-large-font opds/x3-o0-d0-book
python3 test/ui_screens/receipts.py candidate --build "$NEW" --emulator-identity "$EMU" --gdb "$GDB" \
  --parent "$CAPTURE_DIR/base" --out "$CAPTURE_DIR/new"
```

Give exact matrix IDs or live OPDS download IDs. Other lanes still use their own
runners. The commands acquire an emulator slot per fresh boot. Do not hold one
outside them. Use `--jobs 2` for two workers or `--slots 4 5` to restrict the pool.
Keep the same slots and OPDS base `--port` for both commands. The candidate takes
the full parent list, always boots fresh, and compares pictures, refreshes, panel
wire records and traced heap. Live OPDS captures also compare the final SD
file paths and hashes in `files.json`. Network heap uses the unit rule of recording the
first pair. Keep the existing fresh repeats, batch, release and coverage checks.

The parent prints each capture or hit and writes `receipts.json` with entry
digests, times and file inventory digests. Report the counts and this file.
Only offline parents can hit. The key covers the four build artifacts, the
trace-ready BIN, the case and its generated fixture and navigation contract,
the harness, Python and host architecture, GDB file and emulator identity
including the actual CLI, QEMU, ROM and both plugins. Keep the harness unchanged
during the pair. A changed executable with stale identity metadata stops the run.
A damaged entry is refused and captured again. Each hit verifies all copied files.
Panel records follow [the reference reader](../panel_reference/reference.py),
which keeps reset positions and omits their timestamps.

The machine store defaults to `/tmp/crust/keep/receipts`. Each parent trims
it to 8192 MiB by oldest use, skipping active entries. Set `--store DIR` or
`--max-mib N` on the parent or on `python3 test/ui_screens/receipts.py gc`.
Use a separate empty store to measure a fresh parent. Never use a hit as
another independent reading.

`matrix.py` runs one shard for each machine and polarity, so two by default and four
with `--machines x3 x4`. `--jobs` allows one to four concurrent emulators. Use `capture.py` directly for a focused run, for example
`--machines x3 --orientations 0 --dark 0 --groups reader toolbar`. It accepts the
same required build, identity, and output arguments. A selection without any
declared cases, such as `--machines x4 --groups clock`, fails. A focused run is not the
complete matrix. Compare it against the full baseline with the same explicit
selection applied to both manifests:

```sh
python3 test/ui_screens/capture.py --build CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --out CANDIDATE \
  --machines x3 --orientations 0 --dark 0 --groups reader toolbar
python3 test/ui_screens/compare.py BASELINE CANDIDATE \
  --machines x3 --orientations 0 --dark 0 --groups reader toolbar
```

Every declared screen in that selection must exist on both sides. Unknown groups,
missing selected cases, and missing selected screens fail; comparison never uses
the intersection of available screens. Omitted selectors cover all values on
that axis. Without `--machines` a selection needs its X3 cases, and its X4 cases as soon as
one side has any X4 case. Without any selectors, the original strict whole-manifest comparison
remains the default. The Python API accepts the same selection as a dictionary:
`compare(baseline, candidate, {"machines": ["x3"], "orientations": [0],
"dark": [0], "groups": ["reader", "toolbar"]})`.

Before porting an activity, look up its source path in `coverage.json` and take
the union of its `groups` with those of any touched shared implementation. Choose
board, orientation, and polarity coverage explicitly; a focused pass proves only
that selection. Read the inventory's gaps before claiming coverage of a new path.
For a new screen state, extend `screens.json` and `coverage.json`, then record two
new sets using the archived pinned baseline firmware and the new harness. Compare
them before recording the candidate. Give the new generation a fresh directory,
retain its suite/harness/build hashes and both accepted old sets, and never
replace baseline pixels with candidate output. If the pinned firmware cannot
reach the new state, it needs a separately reviewed oracle rather than a claimed
parity baseline.

Each case keeps its exact command, generated input hashes, button script, card,
console log, controller trace, screenshots, and emulator metrics. The root
manifest records executable/build/harness hashes, image byte and pixel hashes,
expected/observed activity, per-screen host and guest time, refresh counts,
controller busy time, and total host time. The matrix manifest also records the
sum of run times, which differs from wall time when shards run concurrently.

The comparison rejects failed captures, mismatched input or harness identities,
missing/extra screens, image tampering, unexpected activities, dimensions, any
changed RGB pixel, refresh-order changes, and refresh-count changes. It emits the
changed-pixel count and bounding box. There are no masks or tolerated pixels.
Firmware artifact hashes may differ so the same harness can check a candidate
port. Host duration and measured busy duration are reported, not equality gates.

Run comparisons in parallel, including real loopback transfers, web
and live OPDS. Follow the machine's [slot rules](../../.agents/rules/testing-debugging.md#emulator-comparison).
Reserve one slot per running emulator, including each concurrent matrix
shard and both sides of a simultaneous pair. Keep the first result. Follow the [repeat rule](../../.agents/rules/testing-debugging.md#repeat-captures)
before attributing a difference to a commit. Report whether it repeated and
whether the parent varies.

Pixels, refresh kinds and counts, and wire bytes are always strict. Judge
heap marks with [network_heap.py](network_heap.py). It applies the
[network heap comparison rules](../../.agents/rules/testing-debugging.md#network-heap-comparisons)
and says which runs to take next. Start with one run per build:

```sh
python3 test/ui_screens/network_heap.py x3-o0-d0-wifi --parent BEFORE/x3-o0-d0-wifi --candidate AFTER/x3-o0-d0-wifi
```

The case ID is the one that the selector prints, with its family prefix.
Each path is a case directory, a `run.jsonl` or a `heap.json`. The runs need
`heap:` steps. [capture.py](capture.py) does not add them. For the peak in use,
run the emulator with `--trace` and leave its `trace.bin` beside `run.jsonl`.
For network cases add `--parent-elf OLD/firmware.elf` and
`--candidate-elf NEW/firmware.elf`. Use the ELF of each run's own image,
including the clock variant. The report keeps the raw and replayed peaks
and identifies each excluded event by boot, site and charge. Unknown paths
stay charged. A summary without replay evidence uses the raw peak for both
sides of the entire comparison. Re-read old traces with their ELFs before
using kept readings for a new batch.
If the step changes network code, an lwIP, mDNS, Wi-Fi or TLS option, or
the SDK revision, run the judge a second time without the ELF arguments
to check the raw peaks of all network cases for changes the replay omits.

The web and complete login lanes need traced images. For a check build,
stage the plain UI image with [guard_pair.trace_build](guard_pair.py)
and pass the resulting directory as `--ui` to the [kit](lane_kit/README.md#capture-and-compare)
while that context is open. Both lanes request `--trace` themselves.
The held web session records `tls-in-flight` and numbered probes. It
requires two consecutive equal free and largest samples without a receive
frame and checks the final `tls` sample for a frame within ten guest seconds.
Only the final `tls` is judged in this sequence. Replace old web recordings
that lack these probes. Replace both polarities of the complete login
case too. The challenge now uses a 20 second poll interval. After the busy
and catalog transfers and a quiet display, capture the challenge before
the poll, then the feed after the successful poll. The heap bounds from
`joined` are 15 and 40 guest seconds. A missed state, active draw, incomplete
trace or timeout fails the capture.

For a repeated offline stock placement or an X3 clipping minute difference,
use [batch_proof.py](batch_proof.py) only at the batch tier. Supply the
distinct case roots containing the stock manifest or the four SD directories.
Pass all readings, parent first, with matching ELFs for stock cases.
For `sd-list/x3-cold`, the proof checks the two export minute digits against
the clipping clock and replaces the file time in the sole book cache folder
name and in `recent.json` only if it matches the book's FAT entry on that card.

```sh
python3 test/ui_screens/batch_proof.py x3-o0-d0-sleep-cover-8 \
  --parent P P2 --candidate C C2 --parent-elf OLD/firmware.elf --candidate-elf NEW/firmware.elf
python3 test/ui_screens/batch_proof.py sd-list/x3-cold --parent P P2 --candidate C C2
```

For the sleep menu each root has just `x3-o3-menu`. Both the minutes and
folder times must vary among the parent readings. Cold still needs different
parent minutes in each of its four parts. The tool lists every refusal.

```sh
python3 test/ui_screens/batch_proof.py sd-list/x3-sleep-menu --parent P P2 --candidate C C2 --shift -32
```

Use `--shift` only to report an explained change in candidate free bytes
(parent heap start minus candidate heap start, here −32). The report subtracts
it from free and minimum beside the raw values. All proofs use the raw heap,
including the original largest block and boot peaks. The tool prints the
[accepted class](../../.agents/rules/testing-debugging.md#accepted-classes-at-the-batch-tier)
and proof on success. The placement proof uses zero-based reading indexes
across both sides. An error leaves the row open.

Two read-only checks help investigate a batch. Neither decides a new class.
Run [reading_proof.py](reading_proof.py) with the reviewed batch directory
containing `images.json`, `proof/SIDE/CASE.json` and `SIDE/runs/CASE`.
The directory names use `+` for a slash in a case ID. Supply all repeats.

```sh
python3 test/ui_screens/reading_proof.py BATCH toast/sleep-crash-all-x3-0 --sides p p2 c c2
python3 test/ui_screens/reading_proof.py BATCH service/x3-o0-d0-login --ports
python3 test/ui_screens/reading_proof.py BATCH opds/x3-o0-d0-sign-in --ports --final-sides p8 c8
```

The reader checks case, side, traced image, event, log, trace and coverage
digests. It checks the original launch when the proof names one. For an
older validation reading it relies on the reviewed proof for image identity.
An unexpected Crash, failed copy, refused launch or missing evidence needs
review. Keep the original readings. Use `--ports` for fixture comparisons
only. It compares call and file digests with just the Host and URL ports
replaced. If sign-in bytes are gone, name the matching controls with the
original raw digest and slot in side order. A port change still needs review.

Give [display_proof.py](display_proof.py) the two runs directories and the
display probes. It checks both one-bit frames against the same BMP and
compares corresponding frames across builds. It reports the gray pixel
count and original false checks separately. Viewer exit clears the panel
before sleep, so this control checks the clear outside the sleep picture.

```sh
python3 test/ui_screens/display_proof.py BATCH/p/runs BATCH/c/runs display75/viewer-0 display78/page-3
```

The script prints a table of the values that differ, each with a class:

| Class | Meaning |
| --- | --- |
| better | No candidate run is worse than any parent run |
| inside the range | The worst candidate run is not worse than the worst parent run |
| placement | The recorded minimum is lower, but the peak in use is not higher |
| not traced | The recorded minimum is lower, and there is no trace |
| small rise | Worse by at most `RISE_LIMIT`, with the bytes |
| rise | Worse by more. Only this class can fail |

`RISE_LIMIT` is 256 bytes. In step 45 the peak in use rose by 8 to 228 bytes in
eight accepted cases, and by 1,368 bytes or more in the declared ones. The exit
status is

- 0 to accept, or to record with `--record`,
- 1 for a rise to report,
- 2 for an input error (a corrupt heap, no marks, different marks, a damaged
  trace or a trace on one side only),
- 3 when more runs are needed: pass all runs again with the new ones, first
  three per build, then six of the parent and three of the candidate. When it
  asks for `--trace`, take the same number of runs again with a trace.

`--release` asks for traces and three runs per build even when the first pair
is equal. Use it before a release or RC. `--record` is for the unit tier and a join: it
reports the marks of a network case after the first pair and exits 0. Any other
case and an input error still fail. `--shift -2048` allows a constant change of
free and minimum heap that the change explains, for example a larger task
stack. Report the shift and its reason.

`NETWORK` in the script lists the groups whose heap can vary. The offline
fixtures `fixture-upd-`, `fixture-kosync-`, `fixture-koauth-`,
`fixture-opds-`, `fixture-plugin-` and `fixture-hub-` stage their screen
without starting the radio, so a heap rise in them counts in the first pair. A test checks that every group with a Wi-Fi or server screen has
the network label.

Ignore an X4 logged panel duration difference of 1-2 ms with identical
bytes. This is a known emulator measurement artefact because the BUSY
deadline floors to whole milliseconds.

### Theme checks

The default run adds 586 cases across the families in
[coverage.json](coverage.json), without [repeats](#theme-cases-that-repeat-another-case).
With both machines it adds 644.
The `x3_themes` list in screens.json adds the three remaining installed
styles to each named X3 group. The plain case checks its stored and installed
theme too. These additions leave the X4 sample alone.
The `draw-charge-*` cases set the emulated X3 BQ27220 state of charge.
They check Home and the status preview because an untitled RoundedRaff
Home omits its battery. For the charging case GDB clears only the USB
argument of `xp_hal_wake_reason` at cold boot to avoid USB sleep.
The gauge keeps positive current for all drawing samples.
`draw-remap` exchanges the two horizontal keys and follows orientation.
`draw-cursor` moves before and after a single character and tries both
bounds. `draw-title` stages a long mixed-direction recent title.

`draw-overlay` uses Power and Down together in a viewer confirmation.
It checks the saved BMP against the open confirmation and both cancels.
On fd624d61d the normal viewer loses gray levels under the confirmation
during feedback. Keep the resulting shot separate from the original.
The viewer stays in portrait. `draw-reader-overlay` saves a nested reader
popup in each orientation and requires exact restoration. Both check the
fast and half requests, four physical refreshes on X3 and the file digest.
The file has logical polarity even when the panel is inverted.

`draw-sd-*` stages the public `test/text_golden/fonts/NotoSans_14.cpfont.gz`
under the three UI size names. It checks discovery and rejects a failed
bind on Home, Library, viewer, keyboard, Transfer, reader status and lookup.
The SD variants also cover the offline OPDS search icon, clock preview,
Library on charge and a Library sleep overlay without live controls.

The extra cases use the same public fixtures,
steps, board restrictions, polarities and orientations as their source groups.
Use the same selection on both captures and on comparison. For example,
append `--groups theme-picker files reader --themes 0 1 2 3 4` to all three
commands. The explicit `--themes` option replaces the default sample and
expands each selected group. Without a group filter it requests 4,320 runs,
or 7,550 with both machines.
`matrix.py` and `assemble.py` also accept `--themes` and `--machines`. Use `--gdb PATH` on
capture or matrix for a Python-enabled RISC-V GDB.

Each `-tN` case stages `uiTheme=N`. After each shot, the runner uses the
ELF and QEMU monitor to read the current byte and identify the installed
style by the address of `UITheme::currentMetrics`. The raw addresses in
`observed.txt` are build-specific. The recording contract checks the script
against the probe and the portable steps in `steps.txt`. Rebind the probe
when replacing the C++ theme storage. The comparison includes the order of
theme installations and display requests, including window coordinates and
the display power-off flag.

A saved 4 loads as 1 on C3 because the enum has four entries
(`rust/crates/xp-ui/src/settings/table.rs:234`, `rust/crates/xp-ffi/src/settings/table.rs:125–147`).
The ordinary `home-theme-4` checks that path. To exercise the fallback in
`src/components/UITheme.cpp:46–47`, each `-t4` case restores 4 in guest RAM at
boot reload and requires stored 4 with Lyra metrics. SD failure occurs before
settings load and runs once per board and polarity. USB and PSRAM Grid need
separate profiles and remain pending.

#### Theme cases that repeat another case

A case without `uiTheme` starts with 1 (`src/CrossPointSettings.h:351`), so
`-t1` stages the same state as the ordinary case. In the `home-theme`
family each `-tN` case also equals one of the other groups. The default matrix
and `select_cases.py` leave out such a repeat (`distinct` in
[themes.py](themes.py)). It compares the settings with the default filled in,
the fixture, the other files, the steps and the injected fault. The ordinary
case of these families carries the theme probes of the `-t1` case that it
replaces, so a focused capture of them also needs `--gdb`.

A `-t4` case is left out only for the families in `GRID_AS_LYRA`. There an
injected 4 sent the same bytes and wrote the same files as 1 on both step 38
images. Families that show or save the value keep their `-t4` case, and
`home-theme-4-t4`, `transfer-t4` and the others that remain still check the
fallback. An explicit `--themes` runs every requested case, repeats included.

`test_theme_repeats.py` runs in the default host lane. It compares the staged
card and the steps of each dropped case with the case that stands for it. It also
lists every source line that reads the stored theme, and fails when one is
added, removed or changed. Then capture the affected families with
`--themes 1 4`, compare each `-t4` case with its `-t1` case, and update both lists.

`theme-picker` starts with each selectable style 0–3, cancels a moved
selection, confirms the same choice, changes to the next style, opens and
dismisses the popup to check replay, then changes again and moves immediately.
The runner checks the number of installs per step, compares the restored
picture, and checks the settings root and Home on exit.

## Refresh evidence

Each screenshot owns the interval from its `before-…` marker to its `after-…`
marker, including navigation transitions. The first screenshot also owns a
`startup` record from process boot (panel counter zero) through its `after-…`
marker. Its ordered API requests, controller signatures, and cumulative panel
count are compared independently. This covers the initial Boot-to-Home paint for
every board, polarity, and home theme, even when the start wait finishes after it.
For groups that navigate before their first shot, startup includes that navigation.
`refresh_requests` records the ordered
SDK calls (`full`, `half`, `fast`, `grayscale`, or `window`), not merely the last
paint. These come from `FreeInkDisplay.cpp:730,947,1004` with the probe flag.

`controller_refreshes` independently records actual waveform evidence:

- X3: QEMU's `uc8279_refresh` trace is indexed by the marker's panel-refresh
  counters. The capture fails if the trace count does not match. It preserves all
  five LUT frame counts, PLL, and busy duration. This also covers asynchronous
  display calls that lack an SDK API-entry log. Despite the emulator trace name,
  this pinned machine's probe selects the firmware's **UC8253** driver. Its B/W
  full, half, and fast banks have 62, 25, and 19 frames respectively; first paints
  and resyncs may promote the requested mode (`uc8253.rs:358–383`). Other
  frame counts belong to grayscale preparation/development. Retain both API
  requests and actual controller signatures; neither substitutes for the other.
- X4: SDK SSD1677 logs record full/half/fast and the controller `0x22` sequence.
  Host-dependent measured milliseconds are removed from the comparison value.
  Grayscale is recorded by the SDK grayscale entry log and panel-refresh count;
  not every grayscale subpass has an SSD1677 B/W mode log.
  The single boot paint includes its trailing completion log even when serial
  draining places it just after the screenshot's final marker; its log count
  must equal the measured panel count. No later navigation occurs in that case.
- On X3 the SD-error picture and its marks stop at the boot breakpoint.
  After the final mark, resume the guest and wait for the held Power key's
  sleep sequence to finish. The wire log includes that whole transfer.

An empty API list can mean an asynchronous paint or no paint; inspect controller
records and counts. An empty controller list on an X4 grayscale interval does
not mean no refresh. The full raw evidence is retained for that distinction.

### Reader sync and notes on loopback

Run each `sync/x3-o0-d0-CASE` guard with [sync_lane.py](sync_lane.py).
Use a fresh output directory and reserve one emulator slot per run. Use the
same free port for both sides of a pair because the wire headers and stored
server account include it. Parallel pairs need different ports.

```sh
python3 test/ui_screens/sync_lane.py --case notes --port 19112 --heap \
  --emulator-identity EMULATOR_JSON --build PARENT_BUILD --out OLD
python3 test/ui_screens/sync_lane.py --case notes --port 19112 --heap \
  --emulator-identity EMULATOR_JSON --build CANDIDATE_BUILD --out NEW --reference OLD
python3 test/ui_screens/network_heap.py sync/x3-o0-d0-notes --parent OLD --candidate NEW --record
```

Use the [paired heap rules](../../.agents/rules/testing-debugging.md#network-heap-comparisons)
for the tier. Omit `--heap` for a base repeat without allocation tracing.
The runner binds its scripted service to `127.0.0.1` and uses a synthetic
account. Keep `restrict=on` even for uploads so that only the loopback
port is reachable and background time sync cannot change the guest clock. A bodyless
exchange can use `guest-http`. Uploads and a deliberately unanswered request
need the TCP relay (`nc` on PATH). The input book gets a fixed FAT date
before boot because that date contributes to the cache path.

`first`, `pull` and `push` exercise the choices. `server-ahead` and
`device-ahead` use automatic sync. Other cases cover account editing,
authentication and registration, HTTP and JSON errors, offline selection,
sleep with two document matching methods, bookmark and clipping uploads,
and dictionary history with a missing file or an incomplete tail.

Keep `result.json`, `requests.json`, `card/` (numbered in raw file-map order),
`panel.trace` and `run/` beside `compared.json`. Compare screenshot pixels,
controller refresh records and counts, ordered HTTP calls including headers
and bodies, and every card file path and content digest.

One guard is weaker. On `fd624d61d`, automatic `device-ahead` sometimes draws
one fewer KOReaderSync frame. Check each side for 31 or 32 refreshes and
4 or 5 KOReaderSync paints (`counts.json`). Retain the raw trace and compare
the final pixels, requests and files strictly. Manual `push` and all other
guards compare the entire refresh sequence.

The comparison checks these generated fields before substitution.

| Case | Fields checked before substitution | Source |
| --- | --- | --- |
| `vocabulary`, `recover` | New line's `id` and `timestamp` in `/vocabulary.jsonl` | `src/vocabulary/VocabularyStore.cpp:142–145,273–280` |
| `notes` | Clipping ID and creation time in the v4 file and the PUT's `id` and `created_at` | `src/ClippingStore.cpp:139–140`, `rust/crates/xp-ffi/src/app/clippings/{sync.rs:99–104,mod.rs:220,wire.rs:67}` |
| `notes`, `sleep` | Session PUT's `device_time` | `rust/crates/xp-ffi/src/app/exchange/sessions.rs:184–191` |
| `binary`, service `reader` | The single reading session's `start` and `secs` | [Session clock checks](session_clock.py) |

Each ID case creates exactly one entry with 32 lowercase hex digits. The
clipping's card and wire values must agree. Times must be integer seconds
between RTC start and the last guest mark, in event order. Session start,
end and duration must agree with the log. The historical session in `notes`
and the new session in `sleep` keep their exact bytes. The substitution leaves
all other bytes in the card files and requests unchanged.

For `binary` and service `reader`, put `riscv32-esp-elf-nm` on PATH.
QEMU logs the two calls to `SessionAccounting::render` in `panel.trace`.
Check the epoch against the X3 RTC reads and take whole seconds between
the two millisecond arguments. Both file values must match exactly.
Keep the raw file in `card/` for sync and `raw-session.jsonl` for service.
A missing symbol, a changed calling convention or an incomplete trace
requires investigation.

### OPDS transfers on a loopback server

The screen groups stage the browser's states without a network. The
`opds_download.py` test runs real transfers instead. The emulator joins its
first open virtual AP and replays `opds_download.steps`. The test serves a
synthetic feed, book and cover on `127.0.0.1` (`10.0.2.2` in the guest).

Pass the number N from the reserved `emulator.slotN` as `--slot N` or set
`EMULATOR_SLOT`. This selects a port only. Reserve the locks separately.
The port is the base plus N minus one. The base defaults to 18080 and the
slot defaults to 1. Set the base with `--port` or `OPDS_PORT`. Command-line
values take precedence. For example, `--port 18739 --slot 2` uses 18740.
A busy port stops the run and the error names the port. Use the same base
and slot on both builds because the port is stored in `opds.json` and its
length can affect heap readings.

The runner counts the panel refreshes while Details opens and from Confirm on Details
until the transfer has ended. It compares both counts with the step 31 native
browser (`cf3fec430`), on X3 in both polarities, and on X4 with `--machines x3 x4`:

```sh
python3 test/ui_screens/opds_download.py --build .pio/build/default \
  --emulator-identity EMULATOR_JSON --out OUT --slot 1
```

Use eink-qemu 0.10.1 or later. Runs in different slots can go on at the
same time under the [slot rules](../../.agents/rules/testing-debugging.md#emulator-comparison).
Keep both count checks. Pass `--report` only to inspect counts without comparing them.
The script waits for guest logs before taking pictures.

For `--cases book cover license sign-in failed`, the CLI child receives
`X4NET=-nic user,model=esp32_wifi,restrict=on,guestfwd=tcp:10.0.2.2:PORT-guest-http`
with the fixture's port. The license case refuses an LCP license without
making a fulfilment request. Sign-in retries a Basic challenge with
synthetic credentials.

Keep `--wifi` and fixed-shift icount. The emulator
delivers each response one guest millisecond after the request. A slow
fixture costs host time and can block QMP. Serve one bodyless HTTP request
at a time, send a small complete response with Content-Length and close
the connection. Do not wait for guest progress in the handler. TLS,
streaming and simultaneous requests are outside this mode.

`--cases cancel` uses a restricted TCP relay (`nc` on PATH). After the first
download paint, the server sends 1,024 bytes and then stops at exactly the
first byte that reaches 5%. It reads the Back key over QMP before sending
small chunks to let the transfer poll the button. Each run has its own
port and QMP socket. The runner records the SHA-256 of every final card
file in `files.json` before the card image is removed.

### Plugin services on X3

The `plugin-locations` group opens the catalog on a card with all three roots,
`/.crosspoint/plugins`, `/plugins` and `/.plugins`. It includes duplicate names,
a quarantined folder, a damaged device file and manifest, browser and device
markers. Stage `.installing` explicitly because a recursive card copy skips it.

[plugin_service.py](plugin_service.py) runs the `service/` guards on fresh cards.
Hold one emulator slot for the command. It runs the images in order using the
same port. Use the suffix of a guard after `service/x3-o0-d0-` with `--cases`,
or omit that option for the whole family. To check repeatability pass the same
build three times. Use a new output directory for each invocation.

```sh
python3 test/ui_screens/plugin_service.py PARENT_BUILD CANDIDATE_BUILD \
  --emulator-identity EMULATOR_JSON --slot 1 --out OUT --cases reader budget
```

| Case | What the firmware does |
| --- | --- |
| reader, offline | Open an XTC book with a sidecar, count a forward turn after the 10-second session minimum, then sleep. The event order is `reader.open`, `reader.session`, `sleep.enter`, `reader.exit`. Exit comes after the drain. Offline has no saved network. |
| catalog, password | Browse, open Details, POST for a ticket, GET a file, write metadata and send `book.downloaded`. Password also mints a token and fetches a server-relative description. |
| login, lists | Request and poll a device code or GET a list index. Browse a bundle and install its manifest and script. |
| budget | Reject the stale token, mint, retry and deliver one more line. Four HTTP operations leave two lines queued. |
| download, cut, replace | Stream a GET to an existing book. Redirect and truncation leave it in place. A complete response replaces it. The first two cases start on staged Hub result screens. |
| error, timeout | Reject a request with 503 and continue to the next plugin, or let a restricted virtual address time out. |
| jobs | Load the runner, list plugins, read the script, hash a fixture, relay a request, fetch to SD (GET with redirect, POST, PUT, PATCH, DELETE) and write multipart data. Submit six jobs, reject the seventh, claim one, reject a stale claim, complete with an error and poll status. |

The host listens on `127.0.0.1` only. The guest uses its loopback alias
`10.0.2.2`. Each slot uses 19300 plus the slot number and, for jobs, a second
port 100 higher. The jobs case keeps `restrict=on` and uses a TCP relay
(`nc` on PATH) only to that second loopback port. The reader also uses a
restricted relay to its fixture port so external SNTP cannot set its clock.
Other cases with a separate body write use ordinary emulator NAT.
The guest-http forwarder pauses the CPU when it receives the headers.

Each `result.json` compares screenshot hashes, refresh order and counts,
controller events, wire transactions, requests (method, path, headers and
body), directory names and file hashes. The event outbox has a per-boot
nonce and RTC timestamp. Keep its original lines and digest in
`raw-events.json`. Check the nonce format and consistency and the timestamp
range and order before comparing the other bytes, including the event
counter. See [plugin events](../../docs/plugin-events.md) and
[SD plugins](../../docs/sd-plugins.md).

### Plugin toasts after a join and before sleep

`plugin_toast.py` installs two synthetic plugins with queued events and
draws their toasts over the Wi-Fi picker, Transfer, manual sync and every
kind of screen that can go to sleep. It opens each screen with the steps and
fixture of a group in `screens.json`. The table `CASES` names the group, the
activity that must be on top, and how the drain starts.

```sh
python3 test/ui_screens/plugin_toast.py --build .pio/ui/ui_oracle \
  --emulator-identity EMULATOR_JSON --out OUT --slot 1 --cases sleep-home
```

A run fails unless each delivered line caused one refresh before the next
request left. Compare two builds by `result.json`: `calls`, `shots`,
`controller`, `triggers`, `transactions` and `wire_sha256` must be equal, and
`events` must have the same order. Key presses are paced by the host, so
compare the guest times inside one drain, not from boot. Heap readings follow
the [network heap rule](../../.agents/rules/testing-debugging.md#network-heap-comparisons).

`--variants failed` rejects one request, `refused` lets the popup fail as if
memory was short, and `retry` rejects the drain in the picker so that Transfer
or manual sync delivers the lines. Those two screens drain once more after the
join, so a rejected line is sent again there. Transfer also restarts the guest
before it joins. The script refuses the popup only after that restart, which
loads the program again. A fixture reply takes one guest millisecond
and all other traffic is blocked. On X4 the script makes the battery reading
fail, because the emulated 0% would skip the join before sleep.

The three `sleep-xtc-gray` cases open a gray XTC page: 480x800, 528x792, and
480x800 with the interface font from the card. The device has the least free
memory there, so they must also match `plugin_toast.golden.json`: the refreshes,
the ordered panel bytes and the last picture. A lost toast, a toast on a white
page or a white sleep screen fails the run. After an intended change of these
pictures, look at the frames and run the cases again with `--update-golden`.
`select_cases.py` names them in the last line of each plan. Run them at every
step. For changes to XTC pages, messages, sleep or the memory that Wi-Fi
leaves, run only [the unit's own cases](../../.agents/rules/testing-debugging.md#case-selection)
in the unit:

```sh
python3 test/ui_screens/plugin_toast.py --build .pio/ui/ui_oracle \
  --emulator-identity EMULATOR_JSON --out OUT --slot 1 \
  --cases sleep-xtc-gray sleep-xtc-gray-full sleep-xtc-gray-font
```

### Page pictures that must be decoded again

A dictionary screen reads the page picture from its pixel cache. If the cache
is gone, it decodes the extracted picture file, and if that is gone too, the
picture in the book. `picture_recovery.py` paints a page with a JPEG, PNG or GIF
picture, makes these files look missing in the emulator, and selects and looks
up a word:

```sh
python3 test/ui_screens/picture_recovery.py --build .pio/ui/ui_oracle \
  --emulator-identity EMULATOR_JSON --out OUT --jobs 4
```

Hold one emulator slot for each job. There are 16 runs on X3. The 32 runs on both machines take about two minutes. The
screens, refreshes and activities must equal those of a run with all files, and
the log must show which file was missing and that the decoder ran. Each case
also runs with a seeded fault, in which the recovery refuses the decoded bytes;
that run must show another picture. The `interlaced` case has a GIF that the
reader cannot decode: every screen must show its empty frame. For changes to picture
decoding, the pixel cache or the dictionary screens, run the script at the
batch tier. In the unit run only [its own cases](../../.agents/rules/testing-debugging.md#case-selection).

### Pages that must be painted again after a loss

A popup, screenshot feedback and the sleep screen paint a page again that
another owner has already left. `presentation_faults.py` has these cases:

- `moved-book`: the next book opens while the finished book moves to `/read`.
  The panel must receive the same bytes as without the move.
- `folder-read`: the folder of the finished book cannot be read again. The
  popup shows over an empty background and the next book opens as usual.
- `options-copy`: a book opens from the options of a file, and the copy of these
  options is refused. The popup shows over an empty background.
- `screenshot`: the frame for the border of a saved screenshot is refused. The
  file must be complete and the page must stay without another refresh. The
  cases `screenshot-list`, `-page`, `-toolbar`, `-gray`, `-picture` and
  `-dictionary` press Power+Down over the other kinds of kept screen.
- `second-sleep`: the reader sleeps with a transparent picture over its open
  toolbar, so the page is painted once for the popup and again for the picture.
  Only X3 has this toolbar.

```sh
python3 test/ui_screens/presentation_faults.py --build .pio/ui/ui_oracle \
  --emulator-identity EMULATOR_JSON --out OUT --jobs 4
```

Hold one emulator slot for each job. There are 32 runs on X3. The 62 runs on both
machines take about three minutes. Each
case also runs with a seeded fault and passes only if the judge rejects that
run for the expected reason. For changes to `PresentationSource`,
`app/scene/kept.rs`, `app/scene/shown.rs`, `ScreenshotBands.cpp` or the sleep
rows, run the script at the batch tier. In the unit run only
[its own cases](../../.agents/rules/testing-debugging.md#case-selection).

### Screenshots of the dictionary screens

A definition, a word selection and a footnote selection give their rows only in
whole bands of 80. `screenshot_rows.py` presses Power+Down on them, the
definition in all orientations and the others in both landscape ones, on X3
or with `--machines x3 x4` on both. The file must equal the screen, and the border and the screen again must be
the only refreshes. In `tight` runs the normal scratch gets no memory, so the
file is made from 64 rows at a time. In `refused` runs there is no memory at
all: no file, a message in the log and an unchanged screen.

```sh
python3 test/ui_screens/screenshot_rows.py --build .pio/ui/ui_oracle \
  --emulator-identity EMULATOR_JSON --out OUT --jobs 4
```

Hold one emulator slot for each job. There are 18 runs on X3. The 36 runs on both
machines take about two minutes. For changes to
`ScreenshotBands.cpp` or `dictionary_redraw.rs`, run the script at the batch tier.
In the unit run only [its own cases](../../.agents/rules/testing-debugging.md#case-selection).

## Special fixtures

All books, dictionary definitions, plugin help, BMP patterns, and settings are
synthetic. EPUB ZIP timestamps are fixed. The XTC fixture reuses
`test/xtc_diff/generate.py`, whose source hash is recorded. Every case receives a
fresh card, fixed RTC `2026-01-01T09:00:00`, `--sleep off`, no turbo and no ghosting.
Only `wifi-populated` enables virtual access points.

A fixture name can have extras after a plus sign: `reader+book:test_tables+overlay`
stages the reader card, replaces the book with `test/epubs/test_tables.epub` and
adds a sleep overlay. `overlay-png:rgba-528x792` adds a generated PNG overlay of that
kind and size. `extend` in [fixtures.py](fixtures.py) lists the extras. The
SD font is the public Noto Sans file of `test/text_golden/fonts`. The protected
book has an encryption record for its first chapter and no license, key or
protected text.

The card font of the `indic-*` groups is `fonts/IndicTest_14.cpfont.gz`. Its four styles are
Noto Sans Devanagari 2.007, Malayalam 2.104, Tamil 2.004 and Sinhala 3.000, cut down to the
text in [fixtures.py](fixtures.py). `fonts/IndicNested_14.cpfont.gz` is Noto Sans Telugu 2.005,
cut down in the same way, and `fonts/IndicDeep_14.cpfont.gz` is that font with more nested
lookups. After a change of a text make the fonts again. Copy
the five files `fonts/NotoSans*/hinted/ttf/NotoSans*-Regular.ttf` of
[notofonts.github.io](https://github.com/notofonts/notofonts.github.io/tree/1409e184a48efb0d93ce4513f9ae5b4e07716afd)
to one folder and run [indic_font.py](indic_font.py):

```sh
pip install fonttools uharfbuzz freetype-py
python3 test/ui_screens/indic_font.py FOLDER_WITH_THE_TTF_FILES
```

The files in the repository were made with FreeType 2.13.2, fontTools 4.69.1 and uharfbuzz
0.57.0. With these versions the result has the same bytes.

A group with `panel` runs on another production panel of its one board: `uc8179`
on X4 or `uc8279d` on X3 (`PANELS` in [capture.py](capture.py)). Its controller
refreshes come from the trace of the panel model.
Normal captures wait for serial quiet and a settled panel.

The first screen starts after the Boot exit log and `Going to low-power mode`,
which the idle main loop logs three guest seconds after its last work
(`lib/hal/HalPowerManager.cpp`), and then one quiet guest second. So the first
press still finds the firmware in its idle state. The first memory report ends
the wait if the firmware never becomes idle. Groups with `"awake": true` in
`screens.json` open an activity that holds the CPU clock, so they skip the wait
for idle. The CLI's `ready` waited for that memory report in every case, at ten
guest seconds.

One case per starting card and board still uses `ready` (`watches_start` in
[capture.py](capture.py)): normal portrait, in the first group with that
fixture. It keeps ten guest seconds of the first screen under observation, so
a late repaint there changes its panel count. For an `awake` group this case
also fails when the firmware becomes idle after all. The other cases stop
watching earlier. Screens after the first were never watched longer than the
one quiet second. Keep these cases in a focused run that asks about late repaints.

The panel counts as settled after 20 ms of host time, 300 ms of guest time
without a refresh and the quiet guest second. The two guest times decide the
result. A longer host time only lets an idle guest run on.

Each manifest entry has `contract_sha256`, a stable key for the case. It covers
the staged card, the steps, the board, the clock and the pacing. It does not
cover the firmware, the emulator or the harness code. Key those separately when
you store captures (`contract_hash` in [contracts.py](contracts.py)).

Sleep captures first wait for `Entering deep sleep`, emitted by
`enterDeepSleep()` after sleep rendering and display/storage shutdown, then use
the normal `wait-quiet:1` panel-settling step. A quiet gap during cover generation
is not completion. Extraction rejects a Sleep screenshot without that log line
inside its own capture interval and before the screenshot. The full ordered API
requests, controller waveforms, panel count, startup record, and pixels remain
equality gates; no trailing refresh is discarded or normalized.
Before each press, the emulator seeks 200 ms of guest log/panel/CPU idle. EPUB
reader groups additionally use `wait-quiet:1` for display stability before
each button. The first reader paint
uses `wait-quiet:2` for display stability so delayed font prewarming cannot swallow
Select.

The `wifi-populated` group enables the three built-in access points on the
isolated QEMU hub. In eink-qemu 0.10.0, `hw/misc/esp32s3_wifi.c:218` adds
0–9 dB of jitter per frame. The strongest two networks are only 5 dB apart.
The CLI pauses the guest to time button presses. The `scan-started` marker
after the last press tells GDB when it can attach to the emulator's socket.
At the first Arduino scan read, `fault.py` restores each network's nominal
RSSI from `hw/misc/esp32_wifi_ap.c:65–69`, keeping the emulator's +96 offset.
It logs the original order and readings in `gdb.log` and fails on a missing,
duplicate or unexpected network. The driver records stay in place for
firmware sorting. Expect PICSimLabWifi, Espressif, MasseyWifi and the hidden
network option. To check repeatability, capture the same build twice with
`--groups wifi-populated` and compare both directories with that selection.
The comparison includes the list, hidden option, SSID keyboard and return.

For `wifi-list`, `reader-sync` and `clock-sync-wifi`, the final Confirm starts a scan.
The script waits for two `Wi-Fi bands=` records, one for the scan and one for
the list. For `clipping-save`, it waits for `Reader action popup bands=` and
then `Rendered page in` when the notice expires. Each wait consumes its match
before the next wait starts. The usual panel quiet check follows these events.
A quiet second alone can end during either transient screen. The emulator's
20 ms host settling time covers fewer guest milliseconds on a busy host.
Recapture both sides with the same harness before comparing these scripts.

Bookmark and clipping lists retain a four-second wait before opening the menu
so a 2.5-second saved notice cannot expire during button-driven paints.
The cache-warning group is an explicit exception: its waiting UI never satisfies
the emulator's CPU-idle heuristic, even with the default 200 ms threshold. That
group disables the CPU input gate and instead waits for display stability after
every button; its route, pixels, and refresh sequence still have exact checks.
QEMU limits its CPU-idle heuristic to three host seconds, which can expire under
host load even when navigation succeeds. These events are preserved in
`input_idle_timeouts`; they are not a substitute for the activity, image, and
refresh checks. Explicit guest-time settling keeps reader input reproducible.

Each case is independent, so an interrupted matrix can be completed with focused
captures and `assemble.py`. Pass source directories in order; later sources
explicitly replace duplicate case IDs. Use a fresh output directory:

```sh
python3 test/ui_screens/assemble.py ORIGINAL FOCUSED_RETRY MISSING_CASES \
  --out COMPLETE --allow-partial
```

`--allow-partial` permits a failed source manifest, but every selected case must
pass and the complete declared matrix must be present. Each schema-2 case stores
its fixture kind, full settings/config inventory, deterministic asset digests,
normalized SD destinations, navigation, pacing, and screen expectations. Assembly
regenerates this contract from the current suite and verifies the recording,
including the emulator's actual staged-file and pacing records. A fixture-only
change, extra/removed config, changed destination, or dropped press requires a
recapture. Assembly cannot stamp an unvalidated recording with the current suite
hash. Image hashes and extracted pixel/refresh/startup records must still match. It records all original manifest hashes and source
code hashes, every replacement, and the current extraction-source hashes. It
never alters raw recordings or images. Case `artifact_dir` and image paths are
relative to the manifest. Keep their relative directory layout when copying
assembled evidence. Historical absolute commands, executable paths, and source
manifest paths remain unchanged as provenance; they are not live artifact locators. Assembled total time is the
elapsed source-recording interval including retries, derived from source manifest
completion timestamps; per-case and per-screen times remain the recorded values.

The Phase 9 pair completes one interrupted X4 dark shard and recaptures library
search after adding an explicit Library initialization wait. Assembly also
associates the late X4 boot completion log with its measured single paint. The
exact original recording source is archived as `p9-o2/capture-v5-recording.py`.

Boot, SD error and Crash use per-process Unix GDB sockets. Boot stops the emulator at
the exit call to `logStartupActivity` in `StartupResources.cpp`, after the
synchronous splash paint and before Home. For a parent without that symbol,
the fixture uses the first `Activity::onExit()`. Use this same harness for both
sides of a comparison. It waits for the X3 Boot band log
or the X4 SSD1677 refresh log before taking the shot with zero settle and
panel-idle delays. The initial blank display event cannot establish readiness.
The CLI holds the session after the last Boot mark. For a receipt, steps.txt
keeps all seven steps. The CLI runs the first six from boot-prefix.txt.
The session sends the seventh, heap:boot, only after GDB confirms the exit
breakpoint. The runner checks the order and success of the steps in
run.jsonl before accepting the recording. The heap command resumes
the guest. On X4 the breakpoint stays inserted until the command finishes,
so the receipt ends with the one Boot paint. On X3 the debugger disconnects
before sampling. The receipt includes the first complete Home plane and
refresh after the Boot marks. A plain capture ends at Boot on both boards.
SD error ejects only that case's emulated `sd-card` before mount. It waits for
the FullScreenMessage band log and holds the guest at the start of `loop()`
(`src/main.cpp:1195`). The SD failure return at `src/main.cpp:1002` skips
normal power input suppression. The emulated held power key can then send
the device to Sleep. This fixture checks the error paint only.
Crash forces the **second** `HalSystem::isRebootFromPanic()` result to true, then
detaches. The second call is the boot routing decision in `src/main.cpp:905`;
the first is HAL initialization. This renders Crash without causing a real
panic, writing a panic record, opening a TCP port, or touching hardware. If that
call ordering or symbol changes, update and revalidate the fixture explicitly.
On X3 the capture waits for the `Crash bands=` log after the final refresh
before taking the screenshot and recording the panel count.
These fixtures validate display routes only. Recovery behavior remains untested.


## Explicit schema-1 migration

Schema-1 evidence is rejected by capture comparison and assembly. Migrate each
accepted recording from a checkout of commit `103558e10`, which contains the matching migration tool and fixtures. Use a new output directory:

```sh
python3 test/ui_screens/migrate.py OLD_COMPLETE --out NEW_GENERATION
python3 test/ui_screens/compare.py NEW_GENERATION_A NEW_GENERATION_B
```

Migration validates every case before creating its output. It regenerates the
expected deterministic inputs, checks the exact config inventory and staging
against retained emulator logs, validates navigation and pacing, then re-extracts
startup from raw logs. All previous image, activity, and refresh fields must agree.
The byte-exact original manifest is retained as `original-manifest.json`; the
migration record names its digest, source, tool digest, and validation performed.
Raw logs, inputs, traces, and images are copied with relative case paths. Disposable
`card.img` files are omitted. Original recordings are never rewritten.

A moved schema-1 tree can also be migrated: retain the manifest's relative image
paths and associated case directories. Migration locates cases from these paths;
it uses old absolute commands only to interpret case-relative input names.
Insufficient raw evidence or a mismatched deterministic fixture fails validation
and requires recapture from the pinned baseline.
