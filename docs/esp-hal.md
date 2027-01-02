# Building the esp-hal reader

[Decision 7](decisions/07-platform.md) describes the move. The application
slot, bootloader, card and saved settings are shared with the Arduino build.
Keep that build on its own Rust toolchain through the switch.

## Build and test

On the development Mac, run these from the repository root. The build uses
Rust 1.101.0, its rust-src component and C3 target, the shared Embassy Cargo
cache, the offline kit and the hybrid slot's RISC-V GCC and esptool. It
builds offline with the lock file. The application descriptor uses the
Unix epoch. The builder remaps source paths for reproducible builds.
On X3/X4, Settings and the descriptor identify a development build by the first
nine digits of its Git commit, for example `2.1.0-crust.11-dev-c8d58a06d`.
The UI oracle uses the version in the product recordings so screens
and requests have the same version text. Each C3 image directory contains the
application, ELF, map and copies of the installed bootloader and partitions
for the emulator.

```sh
export CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo"
export PYTHONPATH="$PWD/firmware:$HOME/pio-slots/crust-offline-kit/pylib:$PWD/test/ui_screens:$PWD/rust/crates/crust-sim:$PWD/scripts:$HOME/.platformio/penv/lib/python3.13/site-packages"
python3.13 firmware/build.py default
python3.13 firmware/build.py ui_oracle
# Match the archived device_control build from 2026 in the card walk.
SOURCE_DATE_EPOCH=1767225600 python3.13 firmware/build.py device_control --release
(cd firmware && cargo test --workspace --locked --offline --features tls-host)
python3.13 -m unittest discover -s firmware
python3.13 firmware/cases.py --out /tmp/crust/found-home x3-o0-d0-home-theme-2
python3.13 firmware/card_cases.py --product /tmp/crust/keep/base-join81/device_control --out /tmp/crust/found-card-cases
```

Use `device_control` for the product's USB commands and screenshots.
The build outputs go to `firmware/target/<profile>`. For a short local
check, give `firmware/cases.py` a list using `--list FILE`
with one `x3-…` or `x4-…` case per line. Use a fresh output directory.
Each child takes one of slots 1 to 4, with a maximum of two children. It runs the product
steps, compares every screenshot and the card inventory with step 81 and
records panel counts. The Mac checker runs `fsck_msdos -n` on a sparse
copy of each FAT32 partition. A failed capture or missing reference fails the case.
Waits for a large picture or a directory scan can be longer than on
Arduino. A wait must preserve every key edge, capture and card comparison.
During development run a release link under the shared heavy lock and
measure commands with [cost.py](../scripts/cost.py).

Check builds use zero directory dates. For a release run
`python3.13 firmware/build.py default --release`. New files and directories
get 1 January at midnight, in the local build year or in the UTC year of
an explicit `SOURCE_DATE_EPOCH`. The application descriptor stays reproducible.
The [filesystem patch](../firmware/vendor/sdmmc-async/CRUST.md) preserves
the original fields through reads, writes and truncation. FAT renames
preserve them too. An exFAT rename creates a newly dated entry, like SdFat.

The [card walk](../firmware/card_cases.py) uses the serial control build
and public books. It checks 33 stops, session records except their times,
the other files byte for byte and the checker result before and after.
It compares [raw creation, access and modification fields](../firmware/card_dates.py)
for every entry on each pair of cards. The date of the reference build
matters. The archived K81 UI oracle uses zero and its serial image used 2026.
The five starting cards cover clean media, repeated and unattached long
name records, two states with one name and two books with one name.
Only the original malformed records may remain on the new image. The
reference also has a stale free count and, with two states, one failed
save. The walk checks the accessible file against the product and checks
the second entry separately.

Run `python3.13 firmware/report.py firmware/target/ui_oracle --log FILE`
on a single serial log from startup through the last paint. The report
counts static data, BSS and no-init bytes like the product build. It
reports instruction RAM and the main stack separately. The two test
profiles print the free heap and largest free block after painting.
The [stack probe](../firmware/board/src/device/marks.rs) fills only the
unused area above each guard on entry and reports the minimum untouched
bytes for each stack. Tasks sharing the main executor share its mark.
A null field means the build or log did not provide a measurement.

The build sets `SOURCE_DATE_EPOCH=0` for the boot descriptor, maps source
paths to `/crust` and takes its inputs from the pinned SDK and the lock
file. An exported source tree needs no Git history.

Hardware work needs a scheduled session under the common device lock.
The separate `card_check` profile is destructive to a prepared test file
during the check. Use it only for bring-up in a supervised session. It
prints the detected format, checks eight reads of the 1 MiB public
`/emb1/check.bin` fixture and checks its eight raw sectors against the
file prefix. It then writes distinct patterns, reads them, restores every
sector and checks the full digest again. It stops before starting the app
if any check fails. See [the fixture and failure tests](../firmware/drivers/src/card/check.rs).

First exercise writes and check the file systems on disposable card images.
Read the device's card type, verify reads and restore the eight test sectors
before allowing the application to write. Verify the reference state on
entry, flash only the application at `0x10000`, and verify it. Use the
control build for automated walks. Keep network settings out of logs.
Restore the reference image and card in the same session, including on
failure. A normal run must reach Home and accept a page turn without a
reset, crash page, memory error or sleep.

### Replay all 970 recordings

Use a clean commit, the two pinned submodules and the offline Mac setup
above. The [runner](../firmware/compare_matrix.py) reads the step 81
store without changing it. Build the UI oracle above and then run the
following commands with new output directories. Use the shared build
lock for both links. Keep the Mac's network sandbox in place during
replay. The fixture servers use loopback.

```sh
keep=/tmp/crust/keep
work=$(mktemp -d /tmp/reader-matrix.XXXXXX)
export TMPDIR=$(mktemp -d /tmp/eink-qemu-matrix.XXXXXX)
python3.13 /tmp/crust/prep58m/lock.py python3.13 firmware/fixture_build.py "$work/fixtures"
sandbox-exec -f /tmp/crust/prep75m/qemu.sb python3.13 firmware/compare_matrix.py \
  --list "$keep/val81/all.txt" --build firmware/target/ui_oracle \
  --fixtures "$work/fixtures" --product "$keep/base-join81/device_control" \
  --gdb /tmp/crust/prep75m/gdb --out "$work/results" --slots 12 --jobs 4
```

For a smaller run replace `--list` and its path with names from that file.
Set `--jobs` to the number of concurrent runs allowed and `--slots` to the
size of the shared pool. Use the same private `TMPDIR` when running several
groups at once. Each worker acquires its fixture ports there before taking
one emulator slot. The [fixture build](../firmware/fixture_build.py)
uses a private Git archive. It supplies a fixed clock and one local time
request for the clock cases. It injects the recorded popup after freezing
the sleep background for the two `sl3-exit` cases. Use the regular oracle
for all other cases. Both images run the application code of the same commit.

OPDS cancellation, the service reader and all sync cases that start
Wi-Fi enable the emulator's idle pacing. Otherwise the guest can exhaust
a 15-second request timeout while a local server answers. When sync
reopens a book, the runner waits for the reader to open, draw a page and
return to idle before the final picture. The service reader waits ten
seconds at Home so that the first cached clock sample expires before opening the book.
The [sync lane](../test/ui_screens/sync_lane.py) checks the session times
on the card against the upload and accepts 15 or 16 seconds for that walk.

Read `results/cases.tsv` for screenshot counts and differences, saved
files, service calls, both refresh counts, panel comparison, file system
check and product readback. The panel comparison counts empty chip selects
just after reset separately. It retains repeated frames and every payload.
The [replay adapter](../firmware/matrix_replay.py) uses the store's rules
for time-dependent names, event IDs and service data. It checks the actual
thumbnail reference before normalizing its time. A worker runs the product
on a clone of the resulting card through its first activity after Boot and
checks the persistence log. The two `opds-legacy` cases deliberately put a
nonempty directory at the temporary file path. The runner requires the
recorded migration failure, unchanged server file and blocker, and the
same two errors when the product boots again. Any other persistence error
fails readback. The separate card walk above checks individual books,
page positions, working files and damaged directory entries.

## Preview boards

Use the profile printed on the [owner checklist](preview-boards.md).
Each command writes only the application, ELF and map in
`firmware/target/<profile>/`. An installed reader keeps its bootloader,
partitions and NVS. Picco keeps the recovery image in its factory slot.
The [flash store](../flash/src/settings.rs) uses all twelve NVS sectors
on Picco through the `picco-nvs` feature. The others keep five sectors.
A profile is part of the update identity. Two S3 boards can have the
same chip ID and different electrical connections.

```sh
python3.13 firmware/build.py sticky
python3.13 firmware/build.py ws397
python3.13 firmware/build.py x4pro
python3.13 firmware/build.py x4c
python3.13 firmware/build.py metalio_eink4
python3.13 firmware/build.py papermono
python3.13 firmware/build.py eego_a4
python3.13 firmware/build.py picco
python3.13 firmware/build.py onepage
```

[The build](../firmware/build.py) selects one chip feature. The eight
ESP32-S3 profiles use `esp-1.100`, `xtensa-esp32s3-none-elf` and Xtensa
GCC 14.2 for the guest. They use one Rust code generation unit and an
LLVM inlining threshold of 20 to fit the complete image in the release
budget. OnePage uses Rust 1.101.0 and
`riscv32imac-unknown-none-elf` for the ESP32-C61. The S3 linker keeps
Xtensa literal pools near their instructions and retains GCC constructors.
The C61 maps flash code and read-only data in one address range. Its
[linker rule](../firmware/board/c61.x) starts code on a separate MMU page.

[The board](../firmware/board/src/device/hardware/preview.rs) takes the
GPIO and peripheral tokens once. [Profile data](../firmware/wiring.json)
selects the pins at compile time. The scanner and the application share one
lock on the input peripherals. A command to the storage task borrows the
card or panel until the reply. On Sticky and OnePage the card and display
share SPI2. A4 uses SPI3 for the card. The other boards use SDMMC slot 1,
with one data wire on X4 Pro, X4 Classic and MetalIO, and four on WS397,
Paper Mono and Picco. [The sector adapter](../firmware/drivers/src/native_sd.rs)
stages 512 bytes in aligned internal memory for the same filesystem as X3.
The [FAT16 adapter](../firmware/drivers/src/card/fat16.rs) presents a
fixed root directory to that filesystem. It leaves the boot sector and
cluster numbers on the card intact. FAT32 and exFAT pass through. USB
gets the physical sectors after the filesystem closes the volume.

[The preview allocator](../firmware/board/src/device/heap/preview.rs) adds the detected
external RAM to the heap, nominally 8 MiB octal on S3 and 2 MiB quad on
C61. After startup the HAL makes 64 KiB of bootloader RAM available to
the internal heap on both chips. The build reserves three allocator
regions for the main heap, reclaimed RAM and PSRAM. A compile-time check in
that module rejects a build with fewer regions. Explicit internal and DMA allocations
stay in internal RAM. General allocations over 16 KiB and requests that
would leave under 64 KiB of internal heap prefer external RAM.

The frame survives a split refresh.
The [display guest](../firmware/guest/Buffered.inc) selects
the existing Rust controller and its product waveform data. Calibrated
panels read and save voltage history through [FLASH](../flash/src/settings.rs).

Sticky and OnePage use USB Serial/JTAG only. On the seven other boards,
[the USB task](../firmware/board/src/device/hardware/preview/usb.rs)
takes the card after unmount, stops the console and takes its pins.
Embassy USB runs the mass-storage class on the S3 full-speed OTG
peripheral. On disconnect the task waits for the current sector operation
and releases OTG before restoring the Serial/JTAG PHY. The application
restarts before returning the card to Files.

### Adding a chip or board without changing X3/X4

The [preview workspace](../firmware/preview/Cargo.toml) builds the same
Rust sources as the [C3 workspace](../firmware/Cargo.toml). Its manifest and the
[driver manifest](../firmware/preview/drivers/Cargo.toml) select the extra
dependencies. Keep them in the preview lock file. The build uses the lock
digest in the vendor path, so even an unused dependency in the C3 lock
can change the ELF. The application header contains the ELF digest.

Keep local package paths relative to the preview workspace. Its links to
the shared sources let Cargo assign the same crate IDs in different
checkouts. Paths starting with `../` for those dependencies can change
the IDs before the compiler remaps source paths. The linked packages keep
their original workspaces and host tests.

1. Add the profile, chip and [size ceiling](decisions/05-budgets.md) in
   [profiles.py](../firmware/profiles.py). Add its SDK pin and bus values
   to [wiring.json](../firmware/wiring.json). Select its panel, card,
   light and USB features in the preview manifest. Keep the board tag
   distinct even for two boards with the same chip.
2. For another chip, select the Rust target, guest compiler and linker
   layout in [build.py](../firmware/build.py). Check how the installed
   loader maps flash, RAM and the entry point. Keep the guest and TLS
   compiler prefix maps. The [Rust wrapper](../firmware/remap.sh) maps
   the checkout to `/crust` and the preview sysroot to `/crust-rust`.
   For C3, panic diagnostics keep the accepted rustup spelling under
   `~/.rustup/toolchains/` even if `RUSTUP_HOME` moves. Use the same home
   directory and pinned toolchain name when comparing with those images.
3. Bind new peripherals in the [preview board](../firmware/board/src/device/hardware/preview.rs).
   Put portable drivers behind the preview features. Test bus bytes and
   errors with fakes. Share the application, storage queue and radio
   tasks. Keep the C3 panel, font mappings and allocator on their existing
   paths. Build the new profile twice in separate clean directories, run
   the comparisons below and add the owner's hardware checks.

To check C3, make two fresh Git archives in different directories, one
from the accepted X3/X4 commit and one from the proposed commit. In each
archive unpack the pinned SDK and its Lucide submodule at their original
paths. Check that `firmware/revision` expanded to that archive's full
commit ID. Set `BASE` and `TIP` to the absolute archive directories.
Use the accepted revision text in both copies for this comparison only.
The following example uses the same release year and oracle version as
the accepted builds. Run from the repository root with the kit above.

```sh
cp "$BASE/firmware/revision" "$TIP/firmware/revision" || exit 1
for tree in "$BASE" "$TIP"; do
  (
    cd "$tree" || exit 1
    export SOURCE_DATE_EPOCH=1798844302
    python3.13 firmware/build.py default --release &&
    python3.13 firmware/build.py device_control --release &&
    SOURCE_DATE_EPOCH=0 python3.13 firmware/build.py ui_oracle
  ) || exit 1
done
for profile in default device_control ui_oracle; do
  for ext in bin elf; do
    file="firmware/target/$profile/firmware.$ext"
    python3.13 scripts/compare_firmware.py "$BASE/$file" "$TIP/$file" || exit 1
  done
done
```

Expect `identical firmware` six times. If an ELF differs, use
`scripts/compare_firmware.py --loaded` to locate the difference. Check
source paths, line numbers and the selected dependency graph before
assuming that the original X3/X4 tests still apply.

### Comparing a preview build

Run the following from the repository root. Keep the Python path from [Build and test](#build-and-test).
Use the configured host build tree for `HOST`, after building its `display_trace` tests. Set
`PUBLISHED` to the folder of published crust.11 binaries and `RESULTS` to a
fresh output folder.

```sh
python3.13 firmware/check_boards.py
python3.13 firmware/check_panels.py "$HOST"
python3.13 firmware/check_images.py --published "$PUBLISHED" --out "$RESULTS"
(cd flash && FLASH_PREVIEW_DIR="$PWD/../firmware/target" CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo" rustup run 1.101.0 cargo test --release --locked --offline preview_images -- --ignored)
(cd firmware/preview && CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo" rustup run 1.101.0 cargo test --locked --offline -p crust-drivers --features sdmmc,drive,card-check)
(cd flash && CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo" rustup run 1.101.0 cargo test --locked --offline --features picco-nvs)
```

[The pin check](../firmware/check_boards.py) compiles the pinned SDK
aggregates with the profile flags. It also changes every field separately
to check that each difference is detected. [The panel check](../firmware/check_panels.py)
compares command and data transactions, payloads and wait requests at
begin, full refresh, fast refresh and sleep for each selected controller.
Probe bytes have [a separate test](../firmware/preview/drivers/tests/panel_id.rs).
[The image check](../firmware/check_images.py) reads both files with
esptool and verifies the header, application identity, page mappings,
load addresses, entry point, size and integrity fields. It checks every
initialized ELF section that the loader or the flash mappings must supply,
including sections split across image segments.
[The installer test](../flash/src/update/tests.rs) checks board and chip
identity and writes the inactive application slot in a flash model. On
Picco, which keeps a factory recovery slot, it only validates the image.
Use an absolute path to the published files for `FLASH_PREVIEW_DIR` to
check the return images as well. A real boot,
the actual display, power draw and radio, card and USB signalling remain
[owner checks](preview-boards.md).

## Dependency direction

* [crust-drivers](../firmware/drivers/src/lib.rs) is portable, safe Rust.
  It depends on embedded-hal, embedded-hal-async, sdmmc-async, embassy-sync and alloc.
  Keys take two ADC samples, a physical power contact and a millisecond
  timestamp. Sensors take an async I²C bus. The X3's
  [gauge profile](../firmware/drivers/src/capacity.rs) advances
  one step per available frame and leaves custom capacities unchanged. The card takes an async
  `BlockWrite` device. A file handle belongs to that mount until close.
  A directory cursor belongs to its handle. A replacement is one request.
  FAT16 presents its fixed root and 16-bit allocation entries to the same
  async FAT32 client. exFAT uses the native sdmmc-async implementation.
  On FAT, repeated single-fragment names in the root and the working
  directory follow SdFat lookup. Where two valid entries have the same
  name, [ordered replacement](../firmware/drivers/src/card/ordered.rs)
  keeps the first slot occupied. It stages the backup using its own
  `.tmp` sibling, then copies through one sector at a time.
  Only the qualification feature imports sha2 for the test digest.
* [crust-flash](../flash/src/lib.rs) is independent. Its `Settings` borrows
  an embedded-storage `MultiwriteNorFlash` region. An I/O error must stay
  distinct from an absent key.
* [crust-bluetooth](../firmware/bluetooth/src/lib.rs) runs the HID central
  over a Bluetooth HCI transport. A [keyboard model](../firmware/bluetooth/tests/keyboard.rs)
  exercises discovery, pairing, stored keys and input without a board.
* [crust-application](../firmware/crates/application/Cargo.toml) builds the
  same xp-ffi source, headers and build script as an rlib. The source
  links keep the two builds on one app, one platform table and the same
  xp-display controller programs. Only the board build supplies the panic
  handler. The `crust_board` build flag connects the SD picker to the
  [flash stream](../firmware/board/src/device/services/updates/card.rs).
  The product keeps its own update callbacks. Cargo builds the portable dependencies from the existing
  [Rust workspace](../rust/Cargo.toml).
* [crust-board](../firmware/board/src/lib.rs) owns platform bindings. Its
  library contains portable ports and the book cipher service. Its C3
  binary links the application and guest. The board depends on the layers
  above. Only the target side imports esp-hal, esp-rtos and the executor.
  No portable module imports the board binary.

The [guest builder](../firmware/guest/__init__.py) compiles the existing
drawing kit, themes, parser and resource callbacks. It stages includes in
the target directory. Change the shared application source to change a
screen. The C++ files in [guest](../firmware/guest) adapt existing class
and callback layouts. The ABI uses borrowed spans, opaque handles and
fixed-width values. Synchronous calls keep all referenced objects alive
until the answer. Never retain a stack address beyond the call.

## Scheduling and ownership

The [entry point](../firmware/board/src/device/mod.rs) starts esp-rtos
on TIMG0 timer 0. All priorities below are scheduler priorities.

| Owner | Priority | Stack in bytes | Work |
| --- | ---: | ---: | --- |
| Main Embassy executor | 2 | 65536 | Probe, mount, serve hardware and complete requests |
| Key scanner | 2 | Shares main | Sample the two ADC ladders and Power every 10 ms, time and queue the edges |
| Application thread | 1 | 16384 | C++ construction, resource binding, startup and synchronous app frames |
| Render executor | 0 | 12288 | Await a paint signal, own the scene lock through painting and signal completion |

Task futures have static storage separate from the stacks. The scheduler
waits for interrupts when the ready queue is empty. A guest delay blocks
that thread. The application can post several requests before the renderer
runs. The [paint queue](../firmware/board/src/paint.rs) combines requests
until a batch is taken. A blocking serial write marks that handoff. A
synchronous request waits for its own batch to finish. An application
yield lets a pending paint run even when the next frame has no delay. Model guards cover only
short state changes and may never enclose a wait. Render callbacks must
never wait for their own paint.

[The hardware task](../firmware/board/src/device/hardware.rs) owns SPI2
(clock 8, input 7, output 10), the panel (select 21, data 4, reset 5,
busy 6), card select 12 and the shared X3 card rail or X4 latch 13.
On X3, I²C0 uses SDA 20 and SCL 0 for the gauge, RTC and motion sensor.
ADC1 samples GPIO1 and GPIO2. GPIO3 is the power contact. Probe results
and the stored override select the shared X3/X4 image at runtime.
BoardConfig supplies the guest's geometry. Read the controller's current
width and height before using any band.

A bounded Embassy channel sends hardware work. The guest holds a recursive
mutex until reply, including the whole interval from panel select to
deselect. The requester sleeps on a semaphore while the service awaits the
bus, pin or timer. Never issue an SD operation inside a selected panel
transaction. Use an already resident band. xp-display controls order, data
and refresh policy. The renderer lends a source until finish or transfers
ownership in a deferred baseline. Raw wake sampling must leave key edges
for the next application poll. Time uses the monotonic clock for intervals
and a calendar read plus the application's timezone for local time.

## Sleep and wake

The [application driver](../rust/crates/xp-ffi/src/app/driver.rs) owns the
idle deadline, Power gestures and sleep phases. During a 10 ms input wait,
the guest blocks until the next key sample. It shares the scanner's timer.
The scheduler waits for an interrupt when all threads are blocked. There
is no 10 MHz clock step.

[Sleep callbacks](../firmware/guest/include/Sleep.h) keep the power lock
while the application stops the page turner, saves reader state and draws
the selected sleep screen. Quick resume keeps the existing
`/.crosspoint/sleep_frame.bin`. Other screens remove an old frame. After
any upload, stop Wi-Fi and motion sensing and finish the panel sleep
command. Only then can the hardware task drain the card, stop the console
and disarm the watchdog. A held Power key can delay sleep indefinitely.

[C3 power control](../firmware/board/src/device/power.rs) holds GPIO13
low (X3 card rail or X4 latch) and panel RESET high. It waits for release
before arming the active-low Power contact on GPIO3 for deep sleep.
The other keys modify startup after waking. They do not wake the chip.
The control image restarts in place of deep sleep and skips parking at
startup. Use the emulator or a supervised manual check for real sleep.

The [wake check](../firmware/drivers/src/power.rs) samples the keys
before mounting the card. A Power hold must last until 400 ms of uptime.
The saved short-press setting can also admit a click. A USB power-on or a
rejected click goes back to sleep. A valid Power wake can skip the splash
and [restore the saved frame](../firmware/guest/include/Application.h).
Other resets take the normal startup path.

The X3 reads charge and signed current through the same [I²C
owner](../firmware/drivers/src/sensors.rs) as the clock and tilt sensor.
The [capacity check](../firmware/drivers/src/capacity.rs) runs on that
owner too. The X4 uses calibrated ADC1 on GPIO0 and a separate USB input.
Both feed the [shared battery policy](../rust/crates/xp-ffi/src/hal/power.rs).

For idle measurements add `--power-trace` to a `ui_oracle` or
`device_control` build. The [test hook](../firmware/board/src/device/power_trace.rs)
uses the scheduler’s normal wait with interrupts enabled. On this test
build the linker routes interrupt dispatch through a counter. The first
interrupt after each idle entry counts once, under the first pending
source. `noirq` counts returns without dispatch. Check `debug` as a
debugger can prevent a wait. Divide each source count by the reported
interval in seconds. Scans, application frames and delays are work
counts. Exclude intervals containing input, painting or boot when
measuring idle.

## X3 and X4 selection

The [hardware task](../firmware/board/src/device/hardware.rs) drives GPIO13
high before opening flash. On an X4 this holds the battery latch after the
user releases Power. Both boards keep the pin high during card operations.
See `BoardConfig.h` lines 942–980 and `HalPowerManager.cpp` lines 103–111.

Use the first matching row. The two settings are unsigned bytes in the
`cphw` namespace. A saved choice skips the bus test. It still runs the
panel test for that board.

| Input | Board | Write to `dev_det` | Product source |
| --- | --- | --- | --- |
| `dev_ovr` is 1 or 2 | 1 selects X4, 2 selects X3 | None | [gpio.rs](../rust/crates/xp-ffi/src/hal/gpio.rs) 18–28 |
| Otherwise `dev_det` is 1 or 2 | 1 selects X4, 2 selects X3 | None | `gpio.rs` 21–28 |
| Both probe scores are at least 2 | X3 | 2 | `XteinkDetect.cpp` 680–692, `gpio.rs` 29–43 |
| Both scores are zero | X4 | 1 | Same |
| Any other pair | X4 for this boot | None | Same |

Each [probe](../firmware/drivers/src/sensors.rs) scores one point for
each row below. It uses 400 kHz I²C with a 6 ms transaction timeout,
releases both pins and waits 2 ms between passes. A failed read scores
nothing for that chip. Addresses and register numbers are hexadecimal.

| Chip | Required reply | Product source |
| --- | --- | --- |
| BQ27220 at 55 | Register 2C is 0–100 and 08 is 2500–5000 mV, both little-endian | `XteinkDetect.cpp` 628–650 |
| DS3231 at 68 | Register 00, ignoring bit 7, has BCD seconds from 00 to 59 | 652–658 |
| QMI8658 at 6B or 6A | Register 00 is 05 at either address | 660–665 |

### X4 panel selection

Before SPI2 starts, the [probe](../firmware/board/src/device/probe.rs)
switches GPIO10 from output to input with a pull-up for each reply.
It reads status (71) and five version bytes (70) twice. Each pass holds
reset high for 2 ms, low for 1 ms, then high for 30 ms. The gap is 2 ms.
The second low pulse lasts 50 ms if the first pass has a stock ID or a
signature. A signature requires non-uniform version bytes and an idle
status (bit 0 set and status other than FF). A stock ID starts with 00 00
followed by one of the IDs in the first two rows. All numbers below are hex.

| Input, in order | Controller | Product source in `XteinkDetect.cpp` |
| --- | --- | --- |
| Identical versions with stock ID 01 or 40, any status | UC8179 | 120–136, 286–304, 529–551 |
| Identical versions with stock ID 02, 03, 41, 42, 67, 68 or 69, any status | UC8279 | Same |
| Identical versions and two signatures | UC8279 for a third byte in the second row, UC8179 otherwise | 107–136, 286–304, 529–551 |
| Two all-FF versions, first status idle, positive MTP test | UC8179, variant FF | 317–358, 529–551 |
| Any other reply, including disagreement or a floating bus | SSD1677 | 280–366, 527–531 |

The [decision code](../firmware/drivers/src/x4.rs) reads MTP (A2) on a
match or a first idle status. Skip the dummy byte. A5 in the first byte
passes. Otherwise a non-uniform 48-byte block must repeat exactly. Keep
the third version byte for UltraChip. The C3 X4 does not use the X4
Classic's screen type setting. X3 uses its own version test, with 66
selecting UC8279 and all other values selecting UC8253.

### X4 display and power

The [guest](../firmware/guest/Panel.cpp) passes the 800 × 480 profile,
controller and variant to the same xp-display programs as the product.
The panel runs at 16 MHz. Each row occupies 100 bytes. The panel and card
share the bus, so finish a transfer before switching the chip select.

| Program | Refresh and gray levels | Last sleep command and data |
| --- | --- | --- |
| [SSD1677](../rust/crates/xp-display/src/ssd1677.rs) | Active-high BUSY, update command 20, levels 0/85/170/255 | 10 03 |
| [UC8179](../rust/crates/xp-display/src/ultrachip/x4.rs) | Active-low BUSY, refresh 12, reversed rows, levels 0/60/179/255 | 07 A5 |
| [UC8279](../rust/crates/xp-display/src/ultrachip/x4.rs) | Active-low BUSY, refresh 12, gate offset 120, levels 0/43/125/255 | 07 A5 |

On X4, GPIO20 high means USB power. The calibrated GPIO0 reading is
half the cell voltage. The [divider conversion](../firmware/drivers/src/power.rs)
rounds at the midpoints of the product's 10% steps. A failed sample
gives 0%. See `BatteryMonitor.cpp` lines 822, 1005–1009 and 1137–1169.
Only X3 starts the clock chip and offers a motion sensor. Both boards
use the [key scanner](../firmware/drivers/src/keys.rs) on GPIO1 and GPIO2
and the active-low Power contact on GPIO3.

The [shared sleep path](../firmware/guest/include/Sleep.h) finishes the
screen and file work. The [power driver](../firmware/board/src/device/power.rs)
holds GPIO13 low and panel reset high. It waits for Power release before
arming a low level on GPIO3 for wake. On battery the latch can cut power.
The next Power press then starts the reader from a cold boot.

### Check an X4 by hand

Use a public test book with text and gray pictures. Compare with the
same board running 2.1.0-crust.11, with the same settings. Repeat these
ten steps on each panel. The table gives the checks that vary by panel.

1. Start on battery and release Power. The reader stays on and reaches Home.
2. Open Files, move in both directions and go back. Each front key performs its assigned action once.
3. Open a book and turn pages both ways with the side keys. The page changes once per tap.
4. Force a full refresh. The whole page becomes clear, including both edges.
5. Turn several text pages. Fast updates leave the same text and margins as the release.
6. Open a gray picture and turn to the next one. Check shades and orientation against the table.
7. Repeat with inversion enabled, then restore the setting. Light and dark switch and return without lost rows.
8. Connect and disconnect USB. The USB indication follows the cable and the battery reading stays plausible.
9. Let the reader time out on battery. The selected sleep image remains. Hold Power to resume at the saved page.
10. With USB connected, request sleep and release Power. The reader stays asleep until the next Power press and resumes without an extra page turn.

| Panel | What to inspect in steps 4–7 and 9–10 |
| --- | --- |
| SSD1677 | Check gray polarity against the physical release. Its emulator can swap light and dark. The sleep image should remain stable. |
| UC8179 | Check the first and last rows, picture orientation and gray steps. Check for old text after wake. |
| UC8279 | Check both margins, the progress bar and gray steps. Check for a clipped or shifted first page after wake. |

## Recovery

TIMG1's [watchdog](../firmware/board/src/device/protection.rs) resets the
system after 45 seconds without application progress. A stuck paint also
stops the feed. During a blocking SD installation each successful read
counts as progress. Five RTC words retain the cause and location of a
panic or an abort. A watchdog reset uses the hardware reset reason. The
next boot checks the record, tries to store `/crash_report.txt` with a
card replacement and routes the launch to the shared crash page. Keep the
record if storage fails. The in-memory boot cause remains available for the
page after the card write. A `ui_oracle` debugger may set `CRUST_FAULT`
to 1 for a stalled frame or 2 for a panic.

## Wi-Fi client

The [Wi-Fi activity](../rust/crates/xp-ffi/src/app/wifi) still owns the
keyboard, selection, forgetting a network and the saved entries on the
card. The [station task](../firmware/board/src/device/radio.rs) gives the
application a connected result after association and a DHCP lease. It
starts the DHCP client when the link comes up. A disconnect can keep the
controller for another scan. A power-off request drops the network runner,
socket buffers and controller before the next radio user can start.

[HTTP](../firmware/board/src/http.rs) runs over the same stream interface
in the host tests and on the C3. The application makes one outbound call at
a time. Its [transfer owner](../rust/crates/xp-ffi/src/http_transfer/transfer.rs)
selects headers and credentials, resolves redirects, retries and resumes a
partial file. The [socket task](../firmware/board/src/device/radio/socket.rs)
runs DNS and TCP. It borrows a caller buffer until the operation completes
or times out. The connection closes when the request ends. The board also
has separate adapters for [sync](../firmware/board/src/device/services/sync_client.rs)
and [plugins](../firmware/board/src/device/services/plugin.rs).

[TLS sessions](../firmware/board/src/tls.rs) use the product's wolfSSL
source from the offline kit. The [port](../firmware/tls/client.c) supplies
I/O and allocation callbacks. The first connection offers TLS 1.3 and
1.2 with SNI. A failed handshake gets one fresh connection limited to
TLS 1.2. As in the product, the client does **not** verify the server
certificate. The port uses one session at a time. It needs no Arduino
networking code. To run the loopback peers, from `firmware` run
`cargo test --offline --locked -p crust-board --features tls-host`.

[Time sync](../firmware/board/src/device/radio/time_service.rs) uses
`pool.ntp.org`. Foreground clock setup also tries `time.nist.gov`. A
sample updates the system clock. The application records the trusted time
floor through [the flash store](../firmware/board/src/clock_floor.rs).
Foreground setup also sets the X3 clock chip.

A [release download](../firmware/board/src/device/services/release.rs)
lends each body block to the same [installer](../flash/src/update/mod.rs)
as an update from the card. A short write stops the download. Only the
final selection operation sends the installer an end of stream. Dropping
an unfinished job instead signals an error, so a partial download cannot
select an update slot.

## Adding a service

Put the portable algorithm beside the other drivers, parameterized by
the narrowest embedded trait that describes it. Test with a fake device
including an I/O failure. Bind the peripheral once in `prepare`. Await
work in an Embassy task. A synchronous guest caller can submit a request
and block its thread. Never block the main executor on a guest semaphore.
Keep each new service in its own module and test failure paths on the host.

[Heap ownership](../firmware/board/src/device/heap.rs) is shared across the
application, guest and radio. The allocator starts with the smaller region
returned by the bootloader. This keeps the sleep decoder's large buffer
in one region. Optional Wi-Fi routines run from flash to leave enough RAM
for large images. C allocations carry their own size and
alignment prefix. Release in the same allocation family. Reserve before
mutating a file or changing the active page. Propagate allocation failure
to the application memory error path. Return transport or storage errors
to the caller and preserve the previous stored value. Do not turn a
failed read into an empty success. Keep unsafe code in the platform layer,
one operation with a safety explanation per block. Validate sizes and
handle lifetimes at entry. Keep a guest buffer exclusively borrowed through
the final interrupt and release before signalling completion.

## Attachments

### Station and server

The main executor runs [the radio task](../firmware/board/src/device/radio.rs).
A guest thread starts station mode with
`board_station()` and stops it with `board_disconnect(true)`. The shared
Wi-Fi owner still selects credentials and drives the scan and join screens.
A scan returns the driver's order. A joined station reports connected only
after DHCP. The radio task holds the WIFI loan, controller, socket pool and
network runner through the last socket. The application thread can block
on a network reply while the main executor serves hardware and TCP.

The server uses the joined station or starts the hotspot with
[`device::radio::access_point`](../firmware/board/src/device/radio.rs).
The radio task owns the controller and all fifteen socket slots. Two
are for the station's DNS and DHCP clients. The server can use seven TCP
sockets and four UDP sockets. Time sync and a simultaneous outbound
request use the two remaining slots.
A mode change drops the listeners, runner and stack before releasing
the radio. Only a snapshot of the current address leaves the owner.

The [server loop](../firmware/board/src/device/services/server/runner.rs)
borrows the stack and allocates the socket buffers on first use. It
returns them when the last listener closes. In hotspot mode it gives out
leases and answers captive DNS queries. In either mode it can answer
queries for the reader's mDNS name. The loop checks the UDP ports at
10 ms intervals. This keeps an empty UDP receive from repeatedly waking
the network runner on the same executor.

The [socket boundary](../firmware/board/src/device/services/server/socket.rs)
lends a buffer to one operation at a time. The caller waits until the
radio task has finished using it. The [shared session](../rust/crates/xp-core/src/web_wire/session.rs)
still owns the HTTP parser, WebDAV, Calibre discovery and WebSocket
clients. The application still selects the page and draws the QR code.
A software restart consumes a [one-use route](../firmware/board/src/device/services/client.rs)
in RTC RAM on entry to Join Network or return to Home.

[Fetch](../firmware/board/src/server/fetch.rs) and the browser relay use
the station's outbound connection. The [pairing adapter](../firmware/board/src/pairing.rs)
uses the TLS build's wolfCrypt library for the existing browser key
formats. The optional [NearbyTransfer transport](../firmware/board/src/server/nearby.rs)
uses a separate, unassociated station with the `nearby` feature. It
does not run a background service or add a menu item.

On the Mac, build the server fixture with
`python3.13 firmware/loopback/build.py /tmp/crust-server` and run
`python3.13 firmware/loopback/clients.py /tmp/crust-server` from the
repository root. The [clients](../firmware/loopback/clients.py) use
loopback sockets and public in-memory files. The [UDP tests](../firmware/board/tests/names.rs)
exercise the same packet handlers as the board.

### Bluetooth

The reader uses [one central and one GATT client](../firmware/bluetooth/src/host.rs).
The [hardware executor](../firmware/board/src/device/bluetooth.rs)
borrows BT through `RADIO.try_bluetooth()`. It checks
[`WIFI_DEMAND`](../firmware/board/src/radio.rs) and stops on a Wi-Fi request.
Dropping the host releases its packet queues and esp-radio controller before
returning the loan. The shared runtime stops Bluetooth on screen changes,
when storage is exclusive and after 30 seconds idle without a link.

Trouble 0.8 supports both legacy pairing and LE Secure Connections.
The central requests encryption, finds HID input reports and enables
notifications. A [transport adapter](../firmware/bluetooth/src/security.rs)
handles a duplicate Just Works request during encryption. Keep the esp-hal
Bluetooth address on the C3. A remote can distinguish this host from
the Arduino host whose pairing keys it cannot use.

The Bluetooth task borrows [Settings](../flash/src/settings.rs) through
[the shared flash owner](../firmware/board/src/device/services/updates.rs).
It releases the partition before awaiting more work. The [bond table](../firmware/bluetooth/src/bonds.rs)
holds up to four peers in `crust-ble/bonds-v1`. The new host leaves NimBLE
and the SDK's paired list alone. A new bond is saved only after an encrypted
input subscription succeeds. See [switching firmware](crust-differences.md#bluetooth-page-turners).

The [guest bridge](../firmware/guest/Bluetooth.cpp) implements
[`RadioPort`](../lib/BlePageTurner/src/RadioPort.h). It supplies raw edges
and keyboard usages to the [shared router](../rust/crates/xp-ffi/src/ble_runtime.rs).
That router owns button mapping, holds and page actions. The Bluetooth
settings screen uses the same table and the existing settings file.

For a scheduled device check, build `python3.13 firmware/build.py ble_scan`.
This [diagnostic](../firmware/board/src/device/bluetooth/probe.rs) skips the
guest and card, starts the controller twice and scans for five seconds each
time. It counts up to 256 distinct advertisers per pass and never connects.
It prints the count, a local address check, free heap, largest block and
sampled stack space. It prints no names or addresses.

### Storage and updates

The hardware task owns the card and the X4 latch. Keep it high through
ordinary card operations. Only [shutdown](#sleep-and-wake) releases it.
The board binds the flash peripheral once in `prepare`. The
[update bindings](../firmware/board/src/device/services/updates.rs)
open the installed table and lend the driver through `crust_board::c3::FLASH`.
Use the [streaming installer](flash-updates.md) for both card and HTTP
updates. The [clock floor](../firmware/board/src/clock_floor.rs) separates
time observed this boot from time saved by the application. The [SD picker](../firmware/board/src/device/services/updates/card.rs)
reopens the file after confirmation. It releases the card between reads so
rendering can proceed while the installer holds its flash loan.
The [font adapter](../firmware/board/src/device/font.rs) lends only the
installed spiffs font cache. It maps unused C3 data windows and refuses
overlap. Keep the [font format and ESP-IDF dump](flash-inventory.md)
intact when adding other flash clients.
