# Crust Reader

Crust Reader is a fork of [CrossPoint Reader](https://github.com/crosspoint-reader/crosspoint-reader),
an open-source e-reader firmware. It is an **experiment**: a step-by-step
rewrite of the firmware in Rust. It is not meant for stable, everyday use.
Today Crust uses both Rust and C++.
Crust code does not go to CrossPoint as it is. Fixes and ideas from here may
reach CrossPoint as separate contributions.

The [Crust releases](https://github.com/serialx/crust-reader/releases) are normal
GitHub releases, and the updater on the reader offers them. They are still part
of the experiment. The updater does not offer pre-releases (tags that end in `rc`).
There is no fixed schedule for following a new CrossPoint release.

## What this project is for

Crust is an experiment: a Rust rewrite written entirely by AI coding agents.
The code has had no human code review. It is **not** meant to be merged into
CrossPoint as it is, and that is not the goal of this project.

The hope is that Crust is useful to CrossPoint in two ways:

- **As a data point.** It shows what a Rust version of this firmware costs and
  gains, and some of its designs may be worth taking into CrossPoint.
- **As a reference.** If CrossPoint's owners decide to move a part of the C++
  code to Rust, the matching code here can serve as a starting point. That
  saves agent tokens and speeds up the work.

## Compatibility goal

The experiment has one objective: to stay compatible with the CrossPoint
release that has the same version number. This is a goal of the experiment,
not a guarantee to users, and the
[LCP limitation](docs/crust-differences.md#lcp-protected-books) is an exception.

- Both should have the same features, settings, file formats and SD-card layout.
- Flashing either firmware over the other should keep your books, reading positions and settings.
- Differences should be in the implementation only. They are listed publicly.
- Crust adds no features or saved state of its own. Feature requests go to CrossPoint.

## What is different

On the X3 and X4, Crust draws the screen in strips to save RAM.
It checks for updates in this repository. Sync, Plugin Hub and fonts use the same services as CrossPoint.
Crust lacks the release key for LCP-protected books. If you need LCP, use an official CrossPoint release.

See the [list of differences](docs/crust-differences.md) for details, measurements and known gaps.

## What changes in 2.1.0-crust.9

- **Transparent sleep on the X3.** A full-screen PNG can now show the
  page underneath it on Home, in an EPUB book and in Settings, even with
  fonts from the SD card. With an SD-card UI font and two or three
  recent books, Home also stays visible behind “Loading” while the
  covers load.
- **Sleep pictures on the X3 and X4.** Crust saves one
  [copy of each PNG](docs/crust-differences.md#transparent-sleep-with-wi-fi-on)
  in `/.crosspoint/sleep_<number>.ovl` on your SD card. Each copy takes
  156,852 bytes on the X3 or 144,036 bytes on the X4. Going to sleep
  takes longer the first time you use a picture. If memory is tight
  while Crust saves the copy, you may see the default sleep screen once.
- **When the reader cannot keep the page**, you now see the default
  sleep screen. Previously the sleep picture could appear over a white
  background. This also affects the Library with some SD-card fonts.
- **Illustrations in dark mode.** On the X3 in landscape, illustrations
  on an EPUB page keep their light and dark shades under the sleep picture.
- **Home in dark mode.** Since 2.1.0-crust.1rc, book covers on the X3
  and X4 could appear with black and white reversed. They now look
  the same as in light mode, as in CrossPoint 2.1.0.
- **The Library on touchscreen readers.** From 2.1.0-crust.1rc through
  2.1.0-crust.8, [opening the Library](docs/crust-differences.md#opening-the-library)
  could leave Home or the rebuilding message on the screen. The list
  now appears with Back, Search and Refresh.
- **TTF fonts from the SD card on readers with extra memory (PSRAM).**
  Crust could load a whole font file of up to 6 MiB into memory. It now
  [reads the file in parts](docs/crust-differences.md#truetype-fonts-on-the-sd-card),
  as CrossPoint 2.1.0 does. In a host test with two files of the reported
  sizes, the memory held when opening the font fell from 6,040,576 to
  548,864 bytes. Kerning now follows CrossPoint 2.1.0 for every file.
  Fonts that Crust already read in parts can show different letter spacing.
- **Saved OPDS credentials.** If memory runs out while decoding a saved
  password, request header or LCP device identity, Crust shows “Memory error”.
  It keeps the original file and blocks saves to it until it can read it again.
- **Charging on the X3.** The charging symbol could disappear from the
  Library when two parts of the reader checked the battery at once.
  Crust now reads the current in one operation.
  On X3 readers with the second panel type (UC8279), we also fixed a brief
  jump to 100% while the battery was discharging. CrossPoint 2.1.0 has
  the same fault.
- **OPDS downloads.** Crust draws the title before sending the request.
  A quick reply no longer hides the [“Signing in…” message](docs/crust-differences.md#starting-an-opds-download).
- **The X3/X4 release image is smaller.** On a Mac it takes 5,147,696 bytes,
  down from 5,744,624 bytes in 2.1.0-crust.8. CrossPoint 2.1.0 takes
  5,446,960 bytes.
- **Show page as QR** and plugin sign-in now use a larger QR code when the
  text would not fit. Codes that already worked look the same.
- **When memory runs out** during the first check for EPUB protection,
  the reader shows "Memory error" and stops before opening a saved chapter.
- **Built-in Noto fonts** can now draw some pages that used to fail when
  memory was short.
- **EPUB books** can open with less memory when they contain
  [small compressed files](docs/crust-differences.md#small-files-inside-an-epub).
- **The smaller hyphenation and font tables** can take more work on the
  first visit to a page. In [two X3 emulator tests](docs/crust-differences.md#first-layout-and-drawing)
  on dense pages, layout took 1.8% more instructions in one test and
  drawing took 1.28% more in the other.

## Measurements so far

In the [X3 emulator comparison with 2.1.0-crust.8](docs/crust-differences.md#210-crust9-against-210-crust8-in-the-x3-emulator),
the 2.1.0-crust.9 candidate matched both the pictures and the entire
sequence sent to the display in 2,365 of 2,437 cases. Of the 6,444
pictures, 6,363 matched exactly. We tested the two later repairs separately.

In the [step 53 X3 emulator tests](docs/crust-differences.md#step-53-in-the-x3-emulator),
a gray XTC page that needed resizing took longer to turn in Crust than
in CrossPoint 2.1.0. A page that fit the screen turned faster. These
tests do not tell us which firmware is faster on a reader.

### X3 device tests with 2.1.0-crust.9

We compared Crust with CrossPoint 2.1.0 on one Xteink X3. Both were
development builds with serial control enabled. The times include the
screen refresh. They are medians of three or five alternating rounds.
See the [full results and test method](docs/crust-differences.md#x3-memory-and-speed-2026-12-28).

#### Highlights

- **More free memory.** Crust had 194,268 bytes free at Home (72,628 more
  than CrossPoint) and 183,008 bytes on page 13 of the EPUB (57,600 more).
- **Faster EPUB turns.** A forward turn took 935 ms in Crust and 1,041 ms
  in CrossPoint (10.2% faster). Going back from page 13 to 12 took
  954 ms and 1,097 ms (13.0% faster).
- **Faster XTC turns.** Turning from page 2 to 3 took 460 ms in Crust
  and 576 ms in CrossPoint. Both directions were about 20% faster.
- **Opening books.** With a saved layout, the EPUB opened in 3,286 ms
  instead of 3,409 ms. The XTC opened at page 3 in 2,360 ms instead of
  2,496 ms.
- **Faster movement in Settings.** Moving down to Display took 466 ms
  instead of 530 ms.

#### Regressions

Crust was slower on ten actions. In each case the ranges did not overlap
and the medians differed by at least 10 ms.

- **Starting up** took 36 ms longer to show Home.
- From Home, **Library** took 52 ms longer to open and **Files** took
  59 ms longer.
- **Opening the keyboard** for the name of an OPDS server took 22 ms longer.
- **Opening pictures** took 207 ms longer for the BMP and 142 ms longer
  for the PNG. Both pictures displayed correctly in both builds.
- **Deleting the book cache and returning Home** took 66 ms longer.
  **Opening the EPUB without a cache** took 25 ms longer.
- **Opening the orientation picker** took 32 ms longer. Moving to
  **Landscape CW** took 15 ms longer.

### Earlier X3 device tests

The [21 December results](docs/crust-differences.md#x3-memory-and-speed-2026-12-21)
compare 2.1.0-crust.2 with CrossPoint 2.1.0.

#### Earlier issues

- **The image viewer could not open PNG and JPEG files**: in
  2.1.0-crust.1 and 2.1.0-crust.2, it showed "Cannot open file" for PNG
  and JPEG files. BMP files opened. This is fixed in 2.1.0-crust.3.
- **Selecting a word could restart the reader**: in 2.1.0-crust.3, this could
  happen on a book page with a PNG or GIF picture that had no cached pixels or
  could not be decoded. This is fixed in 2.1.0-crust.4.
- **Going to sleep could lose messages or show a white screen**: in
  2.1.0-crust.3, this could happen with a gray XTC page open, a plugin that
  posts a message at sleep and a saved Wi-Fi network. This is fixed in
  2.1.0-crust.4, except for
  [one case on the X3](docs/crust-differences.md#known-gaps) that shows the
  logo instead of the transparent sleep picture.
- **The word selection screen could lose letters**: with an SD-card reading
  font, letters, digits and signs could be missing after Create Clipping or
  Look Up. This happens in 2.1.0-crust.1 to 2.1.0-crust.4 and is fixed in
  2.1.0-crust.5.
- **“Indexing” or “Loading” could show on a white page**: in 2.1.0-crust.2 to
  2.1.0-crust.4, this happened when a book or a picture was opened from Files
  with an SD-card UI font. In 2.1.0-crust.5 the message is over the file list.
- **Some screenshots were not saved**: in 2.1.0-crust.1 to 2.1.0-crust.4, a
  screenshot of a dictionary page, a word selection or a footnote selection
  could fail in [landscape](docs/crust-differences.md#known-gaps). This is fixed
  in 2.1.0-crust.5.
- **“Going to sleep” was over an empty page**: up to 2.1.0-crust.4, this happened
  on the server, Calibre and Hotspot pages of File Transfer on the X3. In
  2.1.0-crust.5 the page stays behind the message when memory allows it.
- **A large picture for the Transparent sleep screen could be left out**: up to
  2.1.0-crust.4, the default sleep screen showed instead. In 2.1.0-crust.5 a PNG
  or BMP can fill the panel. Since 2.1.0-crust.9, the X3 can show a full-screen PNG
  over the Wi-Fi list. The [default screen can still appear](docs/crust-differences.md#known-gaps)
  over a gray XTC page.
- **Indic text looked worse than in CrossPoint**: up to 2.1.0-crust.5, most Indic
  fonts did not join letters on the X3 and X4, Indic titles and file names showed
  as question marks, and the book language was not used. All three are repaired in
  2.1.0-crust.6. What is left is in the
  [known differences](docs/crust-differences.md#indic-text).
- **Lists with Indic names and Indic chapters were slower than in CrossPoint**:
  up to 2.1.0-crust.6, one move in a list of Hindi names took 1,330.5 ms on one
  X3. This is repaired in 2.1.0-crust.7: the same move takes 483.5 ms.
- **Some Indic fonts did not join letters**: in 2.1.0-crust.6 and 2.1.0-crust.7,
  the X3 and X4 did not join letters with fonts whose lookups nest three to eight
  levels deep. This is repaired in 2.1.0-crust.8. The Noto download fonts were
  not affected.

## Devices

The Xteink X3 and X4 come first. They share one firmware image.
Other boards have preview builds. The X4 Pro (UC8279 panel) passed a short
smoke test. [A MetalIO EInk4 user](https://github.com/serialx/crust-reader/issues/1)
confirmed that `2.1.0-crust.8` starts and reads EPUBs normally.
The remaining preview boards have not been checked on hardware.

## Installing

From `2.1.0-crust.9` on, releases include firmware for every board below.
Download your board's file from the
[latest release](https://github.com/serialx/crust-reader/releases/latest)
(`<tag>` is the release version) or [build it from source](#development-quick-start).

| Board | Firmware file |
| --- | --- |
| Xteink X3 and X4 | `crust-<tag>-x3-x4.bin` |
| Seeed Sticky | `crust-<tag>-sticky.bin` |
| Xteink X4 Pro | `crust-<tag>-x4pro.bin` |
| Xteink X4 Classic (X4C) | `crust-<tag>-x4c.bin` |
| M5Stack Paper Mono | `crust-<tag>-papermono.bin` |
| MetalIO EInk4 | `crust-<tag>-metalio_eink4.bin` |
| EEGO Reader A4 | `crust-<tag>-eego_a4.bin` |
| Onyx Picco / BOOX Tiles | `crust-<tag>-picco.bin` |
| OnePage Reader | `crust-<tag>-onepage.bin` |
| Waveshare ESP32-S3-ePaper-3.97 | `crust-<tag>-ws397.bin` |

CrossPoint's web installer installs CrossPoint.

### Flashing

If your reader already has **SD Card Firmware Update**, copy the downloaded
file to the SD card, open that option in Settings and select the file.

For a source build, use a device that allows USB flashing. Do not use the Xteink Unlocker to install Crust.
Connect the device with a USB data cable. After the build, use the
[PlatformIO upload instructions](docs/contributing/getting-started.md#flash)
from the root of your Crust checkout.

## Version numbers and updates

A tag has the form `<upstream version>-crust.<n>`. For example,
`2.1.0-crust.1` means the first Crust revision for CrossPoint 2.1.0.
Release files follow `crust-<tag>-<board>.bin`. The X3 and X4 use `x3-x4`.
The reader checks GitHub for the latest stable release of `serialx/crust-reader`.

## Problems and feature requests

[Report a Crust problem here](https://github.com/serialx/crust-reader/issues).
For a new feature, read the [project scope](SCOPE.md) and
[ask CrossPoint](https://github.com/crosspoint-reader/crosspoint-reader/issues).

## Documentation

These CrossPoint guides describe shared behaviour. For installation and updates,
follow the Crust instructions above.

- [User guide](USER_GUIDE.md), [controls](docs/controls.md) and [focus reading](docs/focus-reading.md)
- [Dictionaries](docs/dictionary.md) and [SD-card fonts](docs/sd-card-fonts.md)
- [Web server](docs/webserver.md) and [API endpoints](docs/webserver-endpoints.md)
- [SD-card plugins](docs/sd-plugins.md) and [plugin events](docs/plugin-events.md)
- [Cache file formats](docs/file-formats.md) and [troubleshooting](docs/troubleshooting.md)

## Development quick start

For the X3 and X4, clone this repository with Git, including submodules
recursively. Run the commands below from the repository root.

For a new setup, use Python 3.13, uv, pioarduino Core 6.1.19 and rustup.
Follow the [first-time setup](docs/contributing/getting-started.md#first-time-toolchain-setup)
for both copies of pioarduino. [CI](.github/workflows/ci.yml) lists the Python dependencies.
Install the Rust compiler and fetch the locked dependencies while online.

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt,clippy,rust-src
rustup target add --toolchain 1.99.1 riscv32imc-unknown-none-elf
python3 scripts/rust_sysroot.py riscv32imc-unknown-none-elf
```

With the tools and dependencies in place, build the shared X3/X4 image.

```sh
pio run -e default
```

The image is `.pio/build/default/firmware.bin`. See the
[Rust guide](docs/contributing/rust.md#toolchain-and-offline-setup) for other targets.

## Credits and licence

Crust is based on [CrossPoint Reader](https://github.com/crosspoint-reader/crosspoint-reader).
Thank you to its maintainers and contributors.

[MIT License](LICENSE)

Copyright (c) 2025 CrossPoint Reader organization
