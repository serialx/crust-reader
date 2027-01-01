# Building the esp-hal reader

[Decision 7](decisions/07-platform.md) describes the move. The application
slot, bootloader, card and saved settings are shared with the Arduino build.
Keep that build on its own Rust toolchain through the switch.

## Build and test

On the development Mac, run these from the repository root. The build uses
Rust 1.101.0, its rust-src component and C3 target, the shared Embassy Cargo
cache, the offline kit and the hybrid slot's RISC-V GCC and esptool. It
builds with the lock file offline. Each image directory contains the
application, ELF, map and copies of the installed bootloader and partitions
for the emulator.

```sh
export PYTHONPATH="$HOME/pio-slots/crust-offline-kit/pylib:$PWD/test/ui_screens:$HOME/.platformio/penv/lib/python3.13/site-packages"
python3.13 firmware/build.py default
python3.13 firmware/build.py ui_oracle
# Match the archived device_control build from 2026 in the card walk.
SOURCE_DATE_EPOCH=1767225600 python3.13 firmware/build.py device_control --release
(cd firmware && CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo" rustup run 1.101.0 cargo test --workspace --locked --offline)
python3.13 -m unittest discover -s firmware
python3.13 firmware/cases.py --out /tmp/crust/found-home x3-o0-d0-home-theme-2
python3.13 firmware/card_cases.py --product /tmp/crust/keep/base-join81/device_control --out /tmp/crust/found-card-cases
```

Use `device_control` for the product's USB commands and screenshots.
The build outputs go to `firmware/target/<profile>`. For a list, use `--list FILE`
with one case per line. Use a fresh output directory. Each child takes one
of slots 1 to 4, with a maximum of two children. It runs the product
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

## Dependency direction

* [crust-drivers](../firmware/drivers/src/lib.rs) is portable, safe Rust.
  It depends on embedded-hal, embedded-hal-async, sdmmc-async, embassy-sync and alloc.
  Keys take two ADC samples, a physical power contact and a millisecond
  timestamp. Sensors take an async I²C bus. The X3's
  [gauge profile](../firmware/drivers/src/sensors/capacity.rs) advances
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
* [crust-application](../firmware/crates/application/Cargo.toml) builds the
  same xp-ffi source, headers and build script as an rlib. The source
  links keep the two builds on one app, one platform table and the same
  xp-display controller programs. Only the board build supplies the panic
  handler. Cargo builds the portable dependencies from the existing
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
| Render executor | 1 | 12288 | Await a paint signal, own the scene lock through painting and signal completion |

Task futures have static storage separate from the stacks. The scheduler
waits for interrupts when the ready queue is empty. A guest delay blocks
that thread. A render request coalesces with pending work. A synchronous
request waits for its generation to complete. Model guards cover only
short state changes and may never enclose a wait. Render callbacks must
never wait for their own paint.

[The hardware task](../firmware/board/src/device/hardware.rs) owns SPI2
(clock 8, input 7, output 10), the panel (select 21, data 4, reset 5,
busy 6), card select 12 and the shared X3 card rail or X4 latch 13.
I²C0 uses SDA 20 and SCL 0. It serves the gauge, RTC and motion sensor.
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

## Adding a service

Put the portable algorithm beside the other drivers, parameterized by
the narrowest embedded trait that describes it. Test with a fake device
including an I/O failure. Bind the peripheral once in `prepare`. Await
work in an Embassy task. A synchronous guest caller can submit a request
and block its thread. Never block the main executor on a guest semaphore.
Keep new operations in their own service module. Each unit replaces its
own absent-service functions and adds a host failure test.

[Heap ownership](../firmware/board/src/device/heap.rs) is shared across the
application, guest and radio. C allocations carry their own size and
alignment prefix. Release in the same allocation family. Reserve before
mutating a file or changing the active page. Propagate allocation failure
to the application memory error path. Return transport or storage errors
to the caller and preserve the previous stored value. Do not turn a
failed read into an empty success. Keep unsafe code in the platform layer,
one operation with a safety explanation per block. Validate sizes and
handle lifetimes at entry. Keep a guest buffer exclusively borrowed through
the final interrupt and release before signalling completion.

## Attachments

**NETC** owns the Wi-Fi controller, station and Embassy network runner.
[The radio ports](../firmware/board/src/ports.rs) receive WIFI and BT
once at boot. Acquire `crust_board::c3::RADIO` and its Wi-Fi lease,
reborrow WIFI to start esp-radio on demand, and own the controller until
shutdown. Allocate packet pools and sockets from internal memory only for
the active service. Put client leaves in
[client.rs](../firmware/board/src/device/services/client.rs) and the
guest tables in [Client.cpp](../firmware/guest/Client.cpp). Read the
saved network only through the application.

**NETS** uses the same Wi-Fi owner for a station or access point.
[server.rs](../firmware/board/src/device/services/server.rs) owns
listeners, UDP, page data and server jobs. Lend a network stack to the
server for its lifetime. Shut down sockets, runners and their pools
before releasing the radio. Use `Shutdown` for a fallible drain.

**BLE** borrows BT from the same radio mutex for the page turner's
lifetime. Quiesce Bluetooth and release its controller, task resources
and memory before Wi-Fi starts. Resume after Wi-Fi releases its lease.
`PageTurner::take_edges` feeds a single input frame. The existing
restart callback lives in [Services.cpp](../firmware/guest/Services.cpp).

**PWR** owns the `Sleep` transition after the last refresh and file
flush. The power callback enters through Services.cpp. Coordinate rail,
button and RTC operations in the hardware task. Preserve the X4 latch
through any ordinary card operation. The normal idle path has no
frequency change.

**BOARDS** adds board pin constructors, probes and controller choices in
the hardware module. Supply an async block device for SDMMC instead of
the SPI transport and give USB exclusive use only after storage drains.
Keep one mounted volume and one owner of each bus. The current test
target is the X3.

**FLASH** binds the peripheral once in `prepare`. The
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
