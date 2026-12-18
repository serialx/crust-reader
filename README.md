# Crust Reader

Crust Reader is a fork of [CrossPoint Reader](https://github.com/crosspoint-reader/crosspoint-reader),
an open-source e-reader firmware. It is an **experiment**: a step-by-step
rewrite of the firmware in Rust. It is not meant for stable, everyday use.
Today Crust uses both Rust and C++.
Crust code does not go to CrossPoint as it is. Fixes and ideas from here may
reach CrossPoint as separate contributions.

The [Crust pre-release](https://github.com/serialx/crust-reader/releases) is for testing.
**There is no stable release yet.** The updater does not offer pre-releases.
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

## Measurements so far

Measured on one Xteink X3 against CrossPoint (medians of three rounds,
times include the panel refresh). Details and the full tables are in the
[list of differences](docs/crust-differences.md#measurements-during-development).

Highlights:

- **About 50% more free memory** from drawing without a framebuffer:
  free heap at Home is 180,652 bytes against 117,392 (+63 KB).
- **Page turns are about 10% faster** (antialiased text, 1,076 ms → 973 ms).
- **Most reader screens are faster or the same**: the reader toolbar opens in
  326 ms against 687 ms, a chapter change takes 1,184 ms against 1,283 ms.
- **With a UI font from the SD card, most screens are faster**: 11 of 15
  measured actions, for example Settings opens in 678 ms against 1,230 ms.

Regressions:

- **List screens such as Settings are slower**: moving down in a list picker
  takes 631 ms against 530 ms (19% slower).
- **The firmware image is 6.5% larger** (+354 KB against CrossPoint 2.1.0).
  It uses 5.4 points more of the application slot (88.5% against 83.1%).

## Devices

The Xteink X3 and X4 come first. They share one firmware image.
Other boards have preview builds. Of these, only the X4 Pro (UC8279 panel)
has passed a short smoke test; the others have not been checked on hardware.

## Installing

For an X3 or X4, download the file ending in `-x3-x4.bin` from the
[pre-release](https://github.com/serialx/crust-reader/releases) or
[build it from source](#development-quick-start).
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
