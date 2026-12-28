## Project Architecture

### Build System: PlatformIO

Routine builds use the [existing environment](environment.md#build-in-an-existing-environment);
first-time IDE/toolchain setup is in [getting started](../../docs/contributing/getting-started.md).
Shared configuration is `platformio.ini` and `partitions.csv`; personal
overrides belong in ignored `platformio.local.ini`.

### Build Environment

Use C++20 without exceptions (`platformio.ini:56`, `platformio.ini:125`). Avoid RTTI. Use `LOG_INF`, `LOG_DBG`, or
`LOG_ERR` from `Logging.h`, not raw Serial output.

Inspect the selected environment and inheritance in `platformio.ini`.
USB-MSC profiles use the prebuilt Arduino/TinyUSB graph instead of the
`firmware_tuned` core rebuild. Preserve pinned platforms, dependencies, and patches.

### Critical Build Flags

Start at `platformio.ini:49` and trace inheritance for the selected profile.
Preserve the contracts behind:
`EINK_DISPLAY_SINGLE_BUFFER_MODE`, `ARDUINO_USB_MODE`,
`ARDUINO_USB_CDC_ON_BOOT`, `USE_UTF8_LONG_NAMES`, and `DESTRUCTOR_CLOSES_FILE`.
The Rust XML core preserves the former Expat GE=0 entity behavior. The SDK
compatibility adapter uses that core; Expat build flags apply only to host
oracles under `test/vendor/expat`, not firmware.

SdFat's `USE_SPI_ARRAY_TRANSFER` / `USE_SEPARATE_FAT_CACHE` depend on
`scripts/patch_sdfat.py` and its dependency pin. SPI array transfers add
send-path stack use; SDMMC uses the block-device interface.
Miniz defines live in `lib/miniz/src/MinizConfig.h`, not obsolete global flags.

### Hardware Abstraction Layer (HAL)

Firmware uses `lib/hal/`, not SDK classes directly:
`HalDisplay` wraps `EInkDisplay`, `HalGPIO` wraps `InputManager`, and
`Storage` (`HalStorage`) wraps `SDCardManager`.
Memory, power, system, time, frontlight, and tilt also have HAL services.
Expose a new SDK capability through the relevant HAL with its mutex, logging,
and error contract.

Use `HalFile` instead of raw SdFat/Arduino handles. Keep file I/O and close under `storageMutex`
(`lib/hal/HalStorage.cpp:46`, `lib/hal/HalStorage.cpp:236`). Bypassing it races `SdSpiCard::m_spiActive` and can end an
SPI transaction against another task's lock, causing FreeRTOS
`xTaskPriorityDisinherit` assertions. No direct `SdFat`, `SdSpiCard`,
`FsBaseFile`, `FsFile`, or `SDCardManager` calls outside the HAL.

Shared state uses established `SETTINGS`, `APP_STATE`, `GUI`, `Storage`,
and `I18N` singleton access rather than threaded pointers.

### File handle lifetime

Local `HalFile` handles close at scope exit through the mutex and
`DESTRUCTOR_CLOSES_FILE`; do not add redundant closes.
Close explicitly before removing/reopening the same path or reusing its handle.
Member handles close at the intended release point, such as `onExit()`.

### Framebuffer ownership

C3 uses [bands and replay](display.md). The following applies only where
a framebuffer exists (`lib/GfxRenderer/GfxRenderer.h:687` and `lib/GfxRenderer/GfxRenderer.h:733`).
For temporary grayscale
overlays, pair successful `storeBwBuffer()` with `restoreBwBuffer()` or discard
when the underlying page changed. Backups are chunked; do not add a second
full-screen buffer. Use renderer/display capabilities for strip grayscale.

`restoreBwBuffer(false)` avoids restoring an older differential baseline when
the glass still shows newer overlay content. Check [GfxRenderer.h](../../lib/GfxRenderer/GfxRenderer.h).
`FrameBufferLoan` lends the existing buffer during builds: no drawing/display
while loaned. Claim exclusive scratch through `lib/Memory/BuildScratch.h`,
release it before restoration, and redraw afterward.

### Storage modes

See `lib/hal/HalStorage.h:30`. USB Drive gives the host exclusive raw SD ownership. Stop filesystem users and
pending navigation; follow `rust/crates/xp-ffi/src/app/usb.rs` and `ActivityManager::loop()`.
Exit through the required restart instead of re-enabling filesystem access early.

### Service and plugin contracts

Plugin-specific policy and formats live in SD-card plugins. Firmware provides generic web
endpoints, bounded jobs, declarative catalog screens, events, and protection
primitives. Browser `plugin.js` runs in the browser; the device interprets
manifests/request templates, not arbitrary JavaScript.

Consult the contract being changed:
- [sd-plugins.md](../../docs/sd-plugins.md): discovery, catalogs, jobs, authentication,
  paths, per-book keys, and isolation.
- [plugin-events.md](../../docs/plugin-events.md): event whitelist, deferred outboxes,
  sleep delivery, sessions, and metadata sidecars; preserve delivery/compatibility.
- [webserver-endpoints.md](../../docs/webserver-endpoints.md): request/response contracts;
  normalize user paths and escape filenames through existing helpers.
- Protected reads: inspect `Epub` and pinned SDK `ContentProtection` before changing
  decrypt-on-read/key handling. Keep service activation policy in plugins.

## Ownership and language boundaries

[The goal](../../docs/decisions/01-objective.md) is a Rust application
library on one platform layer. Only the layer will use unsafe code and C
names. It will have a device implementation and a host implementation for
the Mac.

Keep each screen inside its allocation budget against the parent: no more blocks,
no larger block and no lower minimum of free heap in a paired run. The order of the
allocations may change. After a failed allocation stop the work at once and return the
error; never continue with a part of the memory. For fixed inline storage, test the bound
exhaustively and report overflow.
See `rust/crates/xp-ffi/src/app/epub/children/commands.rs:16`,
`rust/crates/xp-ffi/src/app/epub/children/commands.rs:53`,
`rust/crates/xp-ffi/src/app/row_presenter.rs:240`,
`src/activities/reader/ReaderChromeListActivity.cpp:29`.

Allocate an owner once, fallibly and in place. When a raw target must survive moves,
consume the box into StableOwner before exposing the target, share access and drop once.
See `rust/crates/xp-ffi/src/app/stable_owner.rs:8`,
`rust/crates/xp-ffi/src/app/stable_owner.rs:21`,
`rust/crates/xp-ffi/src/app/stable_owner.rs:40`.

Read settings from the existing snapshot at each use. Do not add a Rust settings cache.
See `rust/crates/xp-ffi/src/app/epub/settings.rs:119`.

In a completed port Rust owns policy, data and file formats. Keep C++ callbacks for
hardware, SDK or third-party services and document any new return from Rust through C++ to
Rust with its necessity, owner, frequency, ABI, stack, heap, flash cost and removal
condition.
See `scripts/check_rust_ports.py:815`.

Allow port lock additions for renamed or split roots with existing targets, justified
physical or one-way calls, or conservative references proved unreachable from that root.
Name the method and reason in policy and treat slot renumbering as a rename.
See `scripts/check_rust_ports.py:815`.

For a required upstream crossing prefer the existing data owner, then name each
unavoidable crossing and upstream commit in policy before regenerating both locks. Trace
sleep-entry, fatal Wi-Fi and rendering crossings in the stack audit.
See `scripts/rust_ports/policy.txt:1`, `scripts/check_rust_ports.py:817`.

Preserve the synchronous order of inherited return calls across the language boundary and
track their removal conditions. Count unused callable slots as ABI growth.
See `scripts/check_rust_ports.py:815`.

Preserve the reader list starting counts of 48, 32, 4 or 24 commands depending on the
owner. Commands occupy 32 bytes. Growable lists add 16 up to 128 commands. Files starts at
32 and tries to add 16. On failure it resets the buffer and tries the smaller increase of
4.
See `rust/crates/xp-ffi/src/app/epub/children/owned.rs:216`,
`rust/crates/xp-ffi/src/app/epub/children/owned.rs:249`,
`rust/crates/xp-ffi/src/app/epub/children/owned.rs:420`,
`rust/crates/xp-ffi/src/app/epub/children/owned.rs:471`,
`rust/crates/xp-ffi/src/app/epub/children/commands.rs:53`,
`rust/crates/xp-ui/src/scene.rs:107`, `rust/crates/xp-ffi/src/app/files/presentation.rs:663`,
`rust/crates/xp-ffi/src/app/row_presenter.rs:240`,
`src/activities/reader/ReaderChromeListActivity.cpp:29`.
