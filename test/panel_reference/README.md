# X3 UC8253 panel reference

The host tests compare pixels. The emulator tests compare every SPI2 FIFO byte inside each panel chip-select interval and track guest allocations across resets. All seven scripts use synthetic public assets, a fresh card, the X3 profile and a fixed RTC.

## Host paint differential

Give `checkBandPaint` the bytes from an independent full paint, native panel height, byte stride, initial background byte and a callback taking `(pixels, nativeRow, rowCount)`. Keep the presentation and its resources alive throughout the call. The callback binds those rows and calls the production painter. The helper checks every byte against its native full-frame offset on every visit. It paints forward and backward with heights 16, 37, height minus one, and full height. This repeats every band, leaves a one-row tail and checks a full guard row on either side. The guard patterns change on the reverse pass.

| Paint covered | CTest | Scope |
| --- | --- | --- |
| Keyboard | keyboard_strip_target | 48 layout, orientation and mode combinations plus the existing long-field corpus. Uses the existing keyboard oracle's SDK painter and frozen row/text expansion. |
| Full-screen message and blank sleep | UiSceneTarget | Built-in and public SD fonts, four orientations, production message commands and boot blank scene. The mixed-resource scene also checks the text/geometry bridge. |
| Reader status, page errors and loading popup | ReaderStatusPixels, ReaderErrorPixels, ReaderPopupPixels | Frozen facts and backing raster. Popup coverage is the overlay draw itself. |
| EPUB page | PageGolden | First sample page under the default buffered matrix. The optional decoded-image lane compares all frozen page fixtures, three planes, four orientations, ordinary and absolute gray. |
| Mono XTC and gray XTH page pixels | boot_ui_abi | Both encodings, all four orientations and all three gray passes at the same ABI used by the reader. |

Whole activities still needing a replayable paint entry on this base include the following groups.

- **Boot splash, default sleep logo and quick-resume moon.** The native bitmap resource calls `GfxRenderer::drawImage`, which passes the image straight to the display. The SDK writes its own framebuffer. The text-golden display stub discards this call, so it cannot certify a logo. See `src/activities/boot_sleep/BootUiActivity.cpp:65`, `lib/GfxRenderer/GfxRenderer.cpp:1001`, `freeink-sdk/libs/display/FreeInkDisplay/src/FreeInkDisplay.cpp:314` and `test/text_golden/stubs/HalDisplay.h`.
- **Home, library, file browser, catalog, settings, crash and network screens.** Lists need their selected rows, labels and covers pinned. Shared headers sample battery and USB state during painting. Several entry paths also publish hit regions or refresh. See `rust/crates/xp-ui/src/home/view.rs`, `src/components/themes/BaseTheme.cpp:326` and `src/activities/RustActivityAdapter.cpp`.
- **Menus, toolbar, confirmation and other popups, dictionary and selection.** Their composed result depends on parent pixels, overlay state or theme footer resources. The toolbar stores a full B/W backup in chunks. See `lib/GfxRenderer/GfxRenderer.cpp:1879` and `src/activities/reader/RustEpubResources.cpp:225`.
- **Book open and turns, standalone image viewer, chapter building, custom/cover sleep, wake restore and File Transfer.** Their entries perform I/O, choose resources, update progress or transmit planes. Replay coverage here applies to the prepared page and status, while the emulator covers the activity transitions. See `src/activities/reader/XtcReaderActivity.cpp:20`, `rust/crates/xp-ui/src/reader/render.rs` and `src/activities/boot_sleep/SleepActivity.cpp:629`.

Run the fast checks in the usual host build:

```sh
ctest --test-dir build/test --output-on-failure -R '^(PanelReferenceReaders|boot_ui_abi|UiSceneTarget|keyboard_strip_target|Reader(Status|Error|Popup)Pixels|PageGolden)$'
```

The slower decoded-image check runs 76 schedules. It tests 18 public EPUBs and one synthetic fixture in four configurations each. The decoded-image comparison uses the full paint from the same executable as the pixel reference.

```sh
cmake -S test/page_golden -B build/reference-strips -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DSTRIP_SPIKE=ON -DSTRIP_IMAGES=ON -DDECODER_SOURCE_DIR="$PWD/.pio/libdeps/default"
cmake --build build/reference-strips --target PageGolden
ctest --test-dir build/reference-strips --output-on-failure -R '^PageGolden$'
```

## Emulator capture and comparison

Each scenario starts with a fresh generated SD card, UC8253 and a frozen RTC. Capture manifests bind the app image and ELF, source commit, staged media, script, four tool binaries, observer sources and evidence files. The runner checks every scripted action and shot, the successful final record, and the reached activities. The Settings picker also has a frozen screenshot. Each packed reference has a companion JSON manifest.

Set `QEMU_SRC` to the eink-qemu checkout at `d1b24a5fbc1bbae7ea31075460f63cd4c989c1dc` and `EINK_CLI` to the CLI executable. The measured CLI was 0.9.1-133cc530. Use a host with GLib, pkg-config, a C compiler, Python, and the RISC-V addr2line from the firmware toolchain. Build both plugins from the reader root in a fresh run directory.

```sh
ref="$PWD/test/panel_reference"
RUN=$(mktemp -d)
ADDR2LINE="$HOME/.platformio/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-addr2line"
sh "$ref/build_plugins.sh" "$QEMU_SRC" "$RUN/plugins"

panel_run() {
  python3 "$ref/run.py" "$@" --addr2line "$ADDR2LINE" --cli "$EINK_CLI" --qemu "$QEMU_SRC/build" \
    --wire-plugin "$RUN/plugins/wire.so" --heap-plugin "$RUN/plugins/heap.so"
}
```

The frozen base is the ordinary X3 `default` firmware at reader `5caf54ee92866801067edfd8a271b0aee8bb0319` and SDK `50ba72b70d7556563bb869f2b1cf0714b244c8f6`. The exact app and matching ELF are in `render-lab/fbf/fbf1/base-x3-5caf54ee9.tar.gz` in the evidence archive. Its SHA-256 is `a896e3a5627b6c203d3126501a0c97be2323e8a467e8b0f0e6e5994f9f748af3`. Set `BASE_ARCHIVE` to its location. Regenerate the six references from that image in a new directory using two independent runs per scenario.

```sh
set -e
BASE_SOURCE=5caf54ee92866801067edfd8a271b0aee8bb0319
BASE_FW="$RUN/frozen-firmware"
GOLDENS="$RUN/goldens"
mkdir -p "$BASE_FW" "$RUN/base-a" "$RUN/base-b"
tar -xzf "$BASE_ARCHIVE" -C "$BASE_FW"
for scenario in settings-popup keyboard reader toolbar image sleep; do
  panel_run "$scenario" --base --source "$BASE_SOURCE" --firmware "$BASE_FW" --out "$RUN/base-a/$scenario"
  panel_run "$scenario" --base --source "$BASE_SOURCE" --firmware "$BASE_FW" --out "$RUN/base-b/$scenario" \
    --pack-with "$RUN/base-a/$scenario" --goldens "$GOLDENS"
done
```

Build the candidate from a clean checkout. The test builder starts a fresh X3 build, fixes the visible version to the base banner, and adds an absolute ELF symbol containing the checked-out commit. The symbol occupies no target memory. After linking, the builder checks the commit again and records the SHA-256 of both outputs in `panel-build.json`. Keep this file with the application and ELF. Capture and check-only both read the artifacts, verify the linked commit with the firmware toolchain's `nm`, and check the ELF digest in the application's ESP-IDF descriptor. Use the checked-in goldens with the recorded tools, or the pair regenerated above for a different host build of the tools.

```sh
CANDIDATE_SOURCE=$(git rev-parse HEAD)
python3 "$ref/build_candidate.py" --out "$RUN/candidate-build" --addr2line "$ADDR2LINE"
CANDIDATE_FW="$RUN/candidate-build/build/default"
mkdir -p "$RUN/candidate"
for scenario in settings-popup keyboard reader toolbar image sleep; do
  panel_run "$scenario" --source "$CANDIDATE_SOURCE" --firmware "$CANDIDATE_FW" --out "$RUN/candidate/$scenario" \
    --goldens "$GOLDENS"
done
```

File Transfer uses a framebuffer-free reference at firmware `985bbf9a461da205bc1c0103a36c28f70082fa2e` and SDK
`8b82aeff245de12006e041eeddf1292812a32b9d`. The Network Mode selection window first appears at zero-based record
111. It writes 10,560 bytes to each plane, with the same ten refreshes for the scenario. Its metadata pins
the matching binary, ELF and capture tools. Use those tools and the retained banner-matched build to pack
two independent runs. The image is in `sync-head/unit1/file-transfer/reference-image/` in the evidence archive.
The tool paths and digests are recorded in `harness/tools/emulator-identity.json`. Set `TRANSFER_FW` to the
image directory and `TRANSFER_SOURCE` to the full commit above.

```sh
panel_run file-transfer --base --permanent 0 --source "$TRANSFER_SOURCE" --firmware "$TRANSFER_FW" \
  --out "$RUN/transfer-a"
panel_run file-transfer --base --permanent 0 --source "$TRANSFER_SOURCE" --firmware "$TRANSFER_FW" \
  --out "$RUN/transfer-b" --pack-with "$RUN/transfer-a" --goldens "$GOLDENS"
panel_run file-transfer --permanent 0 --source "$CANDIDATE_SOURCE" --firmware "$CANDIDATE_FW" \
  --out "$RUN/candidate/file-transfer" --goldens "$GOLDENS"
```

Offline validation recomposes flash from the supplied firmware directory with `--cli "$EINK_CLI"` (or `EINK_CLI` in the environment, or `eink-qemu` on PATH) and checks its digest against the recorded boot. Keep the bootloader, partition table and boot_app0 inputs with the application and ELF.

Add `--check-only` to validate an existing capture against the supplied source, app, ELF and reference. Each `allocations.json` lists block addresses, sizes, owner stacks, reset epochs and allocation/free event numbers. Reset ends the live blocks in the preceding epoch. The heap plugin writes `heap.bin.done` on clean shutdown after flushing and closing the event file. Both the current baseline inventory and `--permanent 0` require its count, digest and time bounds to agree with the trace and resets.

| Script | Reached in the emulator | CS frames | Refresh triggers |
| --- | --- | ---: | ---: |
| settings-popup | Boot, Home navigation, Settings, sleep picker | 152 | 9 |
| keyboard | Connectivity, KOReader settings, text keyboard | 236 | 16 |
| reader | Boot to Home, file browser, cold open, turns 1–12, reader menu, return to Home, warm open at page 12 | 1,687 | 48 |
| toolbar | Toolbar open and dismissal over a reader page | 361 | 14 |
| image | Cold EPUB page with a decoded 96 × 128 PNG | 250 | 11 |
| sleep | Sleep paint, deep sleep, new boot and wake to Home | 238 | 12 |
| file-transfer | Access-point mode and running File Transfer server | 173 | 10 |

Together these scenarios cover 3,097 chip-select intervals and 120 refresh triggers. Accounting for output enables reveals one empty interval at each of the eight boots. For the original seven captures, the earlier observer recorded the same bytes in every non-empty interval.

The original buffered reference has one 52,272-byte framebuffer per boot. The toolbar backup consists of six 8,000-byte blocks and one 4,272-byte tail. Dismissing it frees all seven. The PNG decoder allocates and frees 32,768 bytes. The heap check reports every request of at least 26,136 bytes, and additionally tracks smaller blocks with the known backup owner. Sleep ends the first framebuffer lifetime at reset. All named scenarios were reachable. Glass appearance and real wake hardware require a device.

Each wire record contains the command bytes, total byte count and SHA-256 over the ordered D/C and byte pairs for one chip-select interval. An empty interval counts. The observer tracks GPIO output enables and pull-ups, FIFO refills and reads of the hardware completion bit. It rejects a selected busy launch, stale FIFO, early CS or D/C transition, unsupported DMA, partial byte and unfinished transfer. Reset markers align the wire observer and heap plugin clocks. Packed references normalize only reset timestamps.

Run the fault-injection guests against the actual GPSPI model and newly built wire plugin.

```sh
python3 "$ref/test_wire.py" --cc "${ADDR2LINE%addr2line}gcc" \
  --qemu "$QEMU_SRC/build/qemu-system-riscv32" --plugin "$RUN/plugins/wire.so"
```

The polling guest checks the hand-calculated digest. The interrupt guest sends one 99-byte row in 64-byte and 35-byte bursts, refills after the first TRANS_DONE interrupt and releases CS after the second. Neither step polls CMD. The observer reads the peripheral USR bit before accepting these operations. A separate guest acknowledges the interrupt prematurely and attempts to refill while USR is still set. The other negative guests trigger a peripheral busy drop, two early CS releases and stale FIFO reuse. Dropped or shortened payloads still issue a refresh and must fail byte comparison. `PanelReferenceReaders` runs the fast Python rejection checks. `ReaderPopupStripOriginRejection` checks that shifting the progress fill to the wrong strip fails the guarded pixel differential. Emulator scenarios and the decoded-image matrix run separately.

For the extended FBF-2 evidence packet, run `python3 test/panel_reference/check_delivery.py /path/to/package` to check each completed workload against its own clock log and stream manifest. This works on the original round-two packet as well as the follow-up packet. The follow-up packet also runs the check from `drivers/audit-package.py`.


## Raw wire receipts

A capture producer calls `wire_receipt.record_wire` after the emulator exits
successfully. It supplies the independent composed flash SHA-256. The receipt
contains that digest and the SHA-256 of both `emu/run.jsonl` and the original
`wire.txt`, including its reset timestamps. The writer requires a fresh receipt
in the observer's actual output directory.

Before comparing normalized CS records, call `wire_receipt.verify_wire` for
each role with the expected image's composed SHA-256. Preserve the producer
receipt with the trace. Earlier shared-runner captures carry the raw wire and
journal digests in their original `capture.json` manifest and authenticate the
observed flash from that pinned journal. Simple-screen captures require the
producer receipt for every role.

### Pending toolbar screenshot

With an EPUB toolbar refresh pending, the physical screenshot chord must save the complete BMP and draw both feedback frames. Run the paired control with a buffered stock image and the candidate. The tools directory contains the emulator CLI, QEMU and the wire plugin. The control checks the 53,918-byte BMP, all 317 intervals and all 16 refresh triggers, including the bordered previous plane.

```sh
python3 test/panel_reference/toolbar_feedback.py --stock "$STOCK" --candidate "$CANDIDATE" --tools "$TOOLS" --out "$OUT"
```

Run the large SD-font Auto Turn capture from the repository root with a Python
environment containing FreeType-py and fontTools. Use a buffered stock image and
a candidate with the same build banner. The test generates its public Noto Sans
font and EPUB, opens the picker through the physical buttons, requests the real
USB frame and compares all bytes and panel transfers.

```sh
python3 test/panel_reference/auto_turn_picker.py --stock "$STOCK" --candidate "$CANDIDATE" --tools "$TOOLS" --out "$OUT"
```

The Cover + Transparent regression runs the same picker under both cover modes with a shorter and a narrower EPUB cover, each with alpha BMP, regular BMP and PNG overlays. Run `picker_sleep_cover.py` with the same four arguments and a fresh output directory.

The Auto Turn status regression in `picker_status_rates.py` uses the same arguments. It checks the outgoing menu at all four rates, waits for a timed turn, cancels it, and verifies that the next page waits for physical input. It also checks selecting Off.

The Files Loading regression opens a generated monochrome BMP from a subfolder and a nested subfolder. It compares the displayed folder, all three Loading frames, the destination image and their UC8253 wire transfers against stock.

```sh
python3 test/panel_reference/files_loading.py "$STOCK" "$CANDIDATE" --tools "$TOOLS" --out "$OUT"
```
