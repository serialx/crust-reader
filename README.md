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

## What changes in 2.1.0-crust.10

- **Transparent sleep in the Library.** You can now see the Library
  behind the picture, even with a menu font from the SD card. For a new
  PNG, Crust saves the same
  [copy on the SD card](docs/crust-differences.md#transparent-sleep-with-wi-fi-on)
  as on other screens, in `/.crosspoint/sleep_<number>.ovl`.
- **Transparent sleep in a book.** With a menu font from the SD card,
  the reader menu and lists now stay visible behind the picture.
  You can also see **Text Settings** through the picture in
  **Transparent** mode and, for a book without a cover, in
  **Cover + Transparent** mode.
  For a new PNG in **Transparent** mode,
  **Text Settings** now saves the same copy as the Library.
- [**Bookmarks and Clippings**](docs/crust-differences.md#fixes-in-210-crust10).
  With a menu font from the SD card, the first long press on **Confirm**
  could open nothing in 2.1.0-crust.9. It now opens the pop-up. In our
  tests, **Power + Down** also saved a screenshot on the first visit to
  either list.
- **Dictionary.** When you go back to the book after looking up words,
  the cursor rests on one word and the button says **Select** again.
- **Reader errors.** The X3 and X4 now show **Back** on “Failed to
  index - invalid book” and “Bluetooth still busy. Reopen the book”,
  as in CrossPoint 2.1.0.
- [**Button labels**](docs/crust-differences.md#fixes-in-210-crust10)
  stay visible in landscape. On an empty Home screen in the RoundedRaff
  theme, the battery and clock now appear when enabled. Both follow
  CrossPoint 2.1.0.
- **Confirmation boxes**, the options in Plugin Hub and updates, and the
  keys in **Go to %** fit inside the screen in all four orientations.
- **Fonts from the SD card.** The status preview now shows the letters
  in “AM” and “PM” when the menu font has them. If your reading font
  has a table for shaping letters, Crust may lay out a saved
  chapter once more when you open it. It then reuses the new layout.
- **Font downloads.** During a download, Crust redraws the progress bar
  at most once every five seconds.
- **Calibre on the X4 with a UC8279 panel.** During a transfer, Crust
  refreshes only the status area when the rest of the screen is unchanged.
  The X4 Pro and X4 Classic still refresh the whole screen.
- **Opening pictures on the X3.** The [picture viewer](docs/crust-differences.md#opening-pictures-on-the-x3-in-210-crust10)
  opened a 128 × 96 BMP 52 ms faster and a PNG of the same size 18 ms
  faster in a test on one X3 during development. CrossPoint 2.1.0 was
  still faster in that test.
- **X3/X4 release image.** [Built on a Mac](docs/crust-differences.md#x3-and-x4-image-size-for-210-crust10),
  it takes 5,158,656 bytes, up from 5,147,696 in 2.1.0-crust.9.
  CrossPoint 2.1.0 takes 5,446,960 bytes. Static RAM use is unchanged
  from 2.1.0-crust.9.

## Measurements so far

In the [X3 emulator comparison with 2.1.0-crust.9](docs/crust-differences.md#210-crust10-against-210-crust9-in-the-x3-emulator),
the 2.1.0-crust.10 candidate matched both the pictures and the entire
sequence sent to the display in 1,824 cases out of 2,544 compared.
In the other 720 cases, every difference in the pictures or display
sequence came from a change listed above. Of the 6,650 pictures taken,
5,994 matched exactly.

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

### X3 device tests with 2.1.0-crust.10

On 30 December 2026 we tried 2.1.0-crust.10 on the same Xteink X3.
We did not repeat the comparison with CrossPoint 2.1.0 for this release.

We used the same key presses on two development builds with serial
control, one from the step before the version change and one from the
release commit. We visited Home, the Library, Files, an EPUB book with
page turns and the reader menu, six sections of Settings, About and
the **Check for Updates** row. At 20 of 36 stops the screens matched
pixel for pixel. At the other 16, only the version text, the title
next to it, the version row in About or the charging mark differed.

On the development build of 2.1.0-crust.10 we tried **Transparent**
sleep with a 49,206-byte BMP from the Library with a book selected
and from an EPUB page. The log shows that both times the reader kept
the page and drew the picture over it without an error. We did not
inspect the panel. The reader restarted in place of powering off, so
we did not test deep sleep or a real wake. With Wi-Fi on, **Check for
Updates** found 2.1.0-crust.9 and correctly showed “No update available”.
We installed no update.

We measured free memory offline with the release image built on a Mac.
The readings were the same on all three starts at each screen.

| Screen at startup | Free (bytes) | Lowest free since startup (bytes) |
|---|---:|---:|
| Home | 186,268 | 160,228 |
| EPUB page | 188,208 | 143,496 |

In both cases the heap held 259,560 bytes and the largest free block
was 114,676 bytes. We did not test the X4 on hardware.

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
