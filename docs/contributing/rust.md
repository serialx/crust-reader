# Rust core and C ABI

The firmware links a Rust static library. `rust/crates/xp-core` contains
portable `no_std` code and host tests. `rust/crates/xp-layout` contains EPUB
paragraph/chapter layout and page construction. `rust/crates/xp-shape` contains
the shaper for Indic text.
`rust/crates/xp-ffi` owns the C ABI,
ESP-IDF allocator, and panic handler. Its public header is
`rust/crates/xp-ffi/include/xp_ffi.h`.

The panel ABI is in [xp_display.h](../../rust/crates/xp-display/include/xp_display.h).
SDK board policy selects the controller features. The SDK display facade and bus
own hardware selection and transport; Rust owns controller policy. The SDK adapter
`RustPanelDriver.cpp` formats driver diagnostics. Follow the [SDK display merge checklist](sdk-display-merge.md) when updating the firmware gitlink.

Rust owns the EPUB parsers and layout, page records, build/load codecs, page
rendering, PNG/GIF decoding and image row processing, text measurement, glyph
rasterization and bitmap views, SD font parsing and cache policy, XTC parsing,
and the shared inflater for ZIP, PNG, ContentProtection, fonts and DictZip.
Rust also owns the loaded-font registry, including family/style slots and fallback
IDs. Rust also owns SD faces, per-style storage and the loaded-manager list.
Rust also owns SD discovery, family/size selection, variants and UI fallbacks.
C++ retains physical file I/O, TTF file and face resources, platform callbacks,
JPEGDEC integration, and the native presentation helpers that prepare bands,
resource tables and replay receipts. Screens are Rust owners: the Rust
application owns loop and navigation policy, the activity stack, Home, the EPUB
session and every other screen. Native `ActivityManager` only forwards
navigation, facts and render requests into that owner and keeps the physical
render task, RenderLock and completion notification. See [Screen ownership and
launch](#screen-ownership-and-launch), the [Rust UI ownership guide](rust-ui.md)
and the [chapter pipeline](chapter-pipeline.md) for page ownership and lifetime.

## Screen ownership and launch

Screens are Rust owners in `rust/crates/xp-ffi/src/app`. `App::create` maps a
launch kind to a typed owner and returns `None` when its allocation fails
(`rust/crates/xp-ffi/src/app/mod.rs:603`). `App::navigate` creates the next
owner and replaces the current screen (`rust/crates/xp-ffi/src/app/mod.rs:781`).
A native caller reaches the same path through `ActivityManager` methods that
send `xp_app_event` (`src/activities/ActivityManager.cpp:136-161`). The
shipping `XpAppPlatform` has only the resource, runtime and EPUB leaves
(`rust/crates/xp-ffi/include/xp_app.h:503-510`); there is no native activity
factory or adoption callback. The legacy fixture table is compiled only under
`XP_APP_TEST` (`rust/crates/xp-ffi/include/xp_app.h:258-274`).

A Rust owner starts a child by constructing the typed child owner first. For a
launch ID it calls `App::create` and returns on `None` before resetting input or
changing navigation. It then resets input and queues `Transition::Push(owner)`
on the application (`rust/crates/xp-ffi/src/app/settings.rs:246-255`). The
loop drain retains the parent and installs the child under RenderLock
(`rust/crates/xp-ui/src/app/mod.rs:236-258`). On pop, the application takes the
result under the render guard, exits and drops the child, restores and
publishes the parent, releases the guard, then calls `deliver_result` with a
typed `ActivityResult` (`rust/crates/xp-ui/src/app/mod.rs:183-215`,
`rust/crates/xp-ffi/src/app/mod.rs:1327,1429`). A result-free dismissal is the
`ActivityResult::Dismissed` variant, separate from cancellation and from typed
child data (`rust/crates/xp-ffi/src/app/mod.rs:175-203`).

`RustActivityAdapter` is the remaining C++ `Activity` adapter for host
fixtures. It supplies the model lock, scene-gate publication, input sampling
and loop/render path for those fixtures (`src/activities/RustActivityAdapter.h:9`,
`src/activities/RustActivityAdapter.cpp:79,91,121`). No shipping screen derives
from it.

Native presentation helpers are resource and band adapters under Rust owners.
They do not own navigation or screen state. Examples are
`ListBandPresentation` (`src/components/ListBandPresentation.h:14`), which
records the frames of the image viewer; `SimpleScreenPresentation`
(`src/components/SimpleScreenPresentation.h:19`), which paints native chrome
and resources; the sleep leaves in `SleepDisplay.cpp`, `SleepFiles.cpp` and
`SleepRows.cpp` (`src/activities/boot_sleep/SleepRows.cpp:7`); and the physical
leaf tables in `src/activities/RustAppResources.cpp:182`, `src/activities/reader/RustEpubResources.cpp:677`,
`src/activities/settings/RustSettingsDrawing.cpp:9`, `src/activities/settings/SettingsActivity.cpp:256`, `src/activities/plugins/PluginPhysical.cpp:53`,
`src/activities/home/FilesPhysical.cpp:16`, `src/activities/library/LibraryPhysical.cpp:186`, `src/activities/CatalogPhysical.cpp:151`,
`src/activities/network/WifiSelectionPhysical.cpp:107`, `src/activities/network/UsbPhysical.cpp:45` and `src/activities/reader/XtcPhysical.cpp:254`.

## Toolchain and offline setup

Install rustup and put its Cargo on PATH. From the repository root, install
the pinned compiler **with rust-src**, then fetch dependencies while online.
Use the first target for C3 and the second for C61 (OnePage). You can skip
the target and fetch commands for an MCU you do not build.

```sh
rustup toolchain install 1.99.1 --profile minimal --component rustfmt,clippy,rust-src
rustup target add --toolchain 1.99.1 riscv32imc-unknown-none-elf
python3 scripts/rust_sysroot.py riscv32imc-unknown-none-elf
rustup target add --toolchain 1.99.1 riscv32imac-unknown-none-elf
python3 scripts/rust_sysroot.py riscv32imac-unknown-none-elf
```

Repeat after a compiler or lockfile update, or when using a new Cargo home.
The helper fetches both `rust/Cargo.lock` and the compiler's own locked
dependencies in `lib/rustlib/src/rust/library/Cargo.lock`. PlatformIO may
download board packages. Its RISC-V Cargo build runs offline, rebuilds
`core` and `alloc` with `-Zbuild-std=core,alloc` and enables linker relaxation
with `-Ctarget-feature=+relax`. The pinned compiler warns about this unstable
target feature. Cargo also warns that the `core` and `alloc` package
profiles do not match workspace packages. They apply when Cargo builds the
sysroot. Check the target rustc invocations for `-C opt-level=3` after
toolchain changes. The build sets `RUSTC_BOOTSTRAP=1` in its Rust subprocess
for unstable Cargo options and the Rust `optimize_attribute` feature.

For host Cargo, CMake and CTest commands (including `pio run -t unit-tests`),
run `export RUSTC_BOOTSTRAP=1` in that shell first. Host tests compile the
same marked functions. Keep bootstrap local to this project.

`pio run -e default` runs
`scripts/build_rust.py`, which builds `xp-ffi` in release mode and links it into
the firmware. Cargo outputs live under `.pio/build/<environment>/rust`.
The script never installs toolchains. Cargo
fingerprints and the archive dependency trigger incremental rebuilds and relinking.
The linker places Rust after the firmware libraries so Rust's bundled weak
math helpers do not replace the existing libm and libgcc implementations.

ESP32-S3 environments require the Espressif toolchain and `rust-src`, installed
with `espup`:

```sh
cargo install espup --locked --version 0.17.1
espup install --targets esp32s3 --toolchain-version 1.97.0.0
```

The script selects `cargo +esp` and builds `core` and `alloc` for
`xtensa-esp32s3-none-elf`. Cargo needs registry access on the first S3 build to
fetch the sysroot dependencies; `--locked` keeps their resolved versions fixed.
CI installs the same Espressif toolchain for every S3 matrix entry.

Keep rustup's Cargo on `PATH`. Sourcing `~/export-esp.sh` is not required for
this static library: it uses no bindgen, so it needs no `LIBCLANG_PATH`, and
PlatformIO supplies the GCC linker. The script does not use espup's GCC on `PATH`.

Run the workspace checks from the repository root as part of the
[firmware checks](../../.agents/rules/testing-debugging.md).
Run the full workspace tests on the final commit of a unit that changes
a firmware input and at the join. Reuse the result on an unchanged batch
commit. On earlier commits test the changed packages, their consumers and
fixtures. Include `xp-ffi-tests` for the firmware owner harness.

```sh
export RUSTC_BOOTSTRAP=1
cd rust
cargo fmt --all --check
cargo clippy --offline --workspace --no-default-features --lib --locked \
  --target riscv32imc-unknown-none-elf -Zbuild-std=core,alloc \
  --features band-only,display-ssd1677,display-uc8179,display-uc8253,display-uc8279-x3,display-uc8279-x4,ssd1677-resident,sd-font-catalog,complex-shaping \
  -- --cap-lints warn
cargo test --locked --workspace
```

The [xp-ffi-tests target](../../rust/test/xp-ffi/Cargo.toml) runs the same
[host harness](../../test/home_ui/app_owner/lib.rs) as CTest's
`home_app_owners`. Run it alone with `cargo test --locked -p xp-ffi-tests`
from `rust/`. Its `app-test` feature selects the host services. The firmware
static library keeps its own panic handler and allocator, so its library
test harness stays disabled.

The workspace lint table in [Cargo.toml](../../rust/Cargo.toml) applies to
the firmware crates. The C3 command selects the firmware libraries and
caps lint levels at warnings so that Clippy reaches all crates despite the
existing `indexing_slicing` findings in `xp-core`. Build errors still fail.
The [unit gate](../../scripts/gate.md#rust-idioms) runs the same command
with Cargo JSON output and checks the count of **each** Clippy lint.

From the repository root, run the source check while editing. Use the
lock-free comparison for branches that started before the lock existed.

```sh
python3 scripts/idiom_ratchet.py check
python3 scripts/idiom_ratchet.py compare HEAD^ HEAD --json
python3 scripts/idiom_ratchet.py update
```

The [ratchet](../../scripts/idiom_ratchet.py) scans Git-visible Rust files,
including vendored sources and untracked files outside ignored directories.
It assigns each file to one of two scopes. An unclassified source fails the
check. Missing counters mean zero.

- **Production** covers the firmware archive, its local dependencies and
  build scripts, and sources selected by PlatformIO. The tool reads
  [the build hook](../../scripts/build_rust.py), the
  [panel feature selector](../../scripts/rust_display_features.py),
  [PlatformIO settings](../../platformio.ini) and Cargo manifests in the
  tree being checked. It follows module declarations, literal paths,
  conditional paths and literal Rust includes. It takes the union across
  boards, including the UI oracle and serial control. A shared file stays
  in production even if a test also uses it.
- **Fixtures** include the host harnesses under `test/` and `rust/test/`,
  Cargo test, bench and example targets, and modules reachable only under
  `cfg(test)`, a host feature or another condition excluded in every firmware
  profile. A module used by the firmware from one of these directories
  still counts as production.

During the redesign, report the ratchet results for each unit. The
coordinator [judges the counters once per step](../decisions/05-budgets.md).
A rise expected by the task card does not hold the unit.

Report these production numbers before and after the unit. Use the names
that the tool prints. Give the six site counters (`unsafe`, `exports`,
`imports`, `raw_fields`, `fn_fields`, `extern_c_fns`), `unsafe_statements`,
`unsafe_lines` and `largest_block`. Report the split of `unsafe` into
`unsafe_shipping` (firmware) and `unsafe_host` (host-only) on separate lines.
Measure progress against `unsafe_shipping`. Give `bare_ops` for each crate, the
export caller groups (`native`, `rust`, `extern`, `tests`, `none`) and the
count of each Clippy lint. A site counter may rise only when the task card
expects the rise and a committed allowance card admits it.
`unsafe_statements`, `unsafe_lines` and `largest_block` may rise only
together with sites that an `unsafe` allowance card admits. A replacement
card (`scripts/rust_ports/replacements/`) never admits a rise of these
three.

A rise in production `test_lines` requires one `test_lines` allowance card
for the exact increase. Use it only for an arm of an existing test double
left behind by a typed firmware path or a helper now called only by host
tests. Put new test code in test files.

A rise in production `unsafe_blocks` requires an `unsafe_blocks` allowance
card for the exact increase. Both `unsafe` and `unsafe_shipping` must stay
level or fall. This can happen when one large block or an `unsafe fn`
becomes one block per operation.

`bare_ops` may rise in a crate only with a card for a counter such
as `bare_ops:xp-ffi`. CI compares it with the lock for equality. A name
that enters the group `rust`, `extern`, `tests` or `none` needs a card for
`export_rust`, `export_extern`, `export_tests` or `export_none`, respectively.
No Clippy lint may rise, and no card admits that.
[The port gate page](../../scripts/rust_ports/README.md#moving-rust-code-between-crates)
describes the cards.

Put one unsafe operation into one `unsafe` block, with its own `// SAFETY:`
line that says why this operation is sound at this place. Do not send
different unsafe operations through one block by an enum, a flag or a
function pointer. Keep the explicit inner blocks inside an `unsafe fn` body.
A task card may give expected counts. Report them as numbers. Treat them
as budgets only if the card says so. A unit does not reshape code to reach
one. When it misses one, it reports the difference and the reason.
Moving an unsafe statement into a shared kernel file is no gain by itself.
It is a gain when it removes a duplicate, or when a typed loan replaces a
raw operand so that the caller has no proof duty left.

Use `check` for the worktree. It requires an exact count lock for each file.
Once the worktree matches HEAD, `check` sees no source changes, so use
`step BASE HEAD` to review committed changes against the previous step.
`check`, `update`, `compare` and `step` match each counter separately
for shipping and host-only code. After setting aside unchanged
items, they match identical moves first, then edits in the same file,
then replacements in another file of the same crate. Each deletion counts
once. Only identical moves can cross crates.

On a branch that holds several merged units, `step BASE HEAD` judges each
first-parent merge as its own segment and prints one line for each
([moving Rust code between crates](../../scripts/rust_ports/README.md#moving-rust-code-between-crates)).
So a join merges each unit with a merge commit of its own. A unit without
one shares a segment with the next merge. The join gives the printed lines
in its hand-back.

`check` rejects unmatched additions. For `update`, stage new allowance cards
covering exactly those additions per counter, even when the total falls.
`step` reads committed cards. A new port contract pair always counts as new.
Verify the port inventory on the linked image.

When `check` or `update` refuses a rise that your task card expects, add
the allowance card. When a changed body replaces a deleted one in the same
crate, a replacement card under `scripts/rust_ports/replacements/` credits
that pair only if the totals of the crate and of production do not rise.
Do not edit the lock by hand, lower a guard or skip the stage. The port
locks and the ratchet answer different questions. A port lock rejects
every new root, pair or slot and every stale entry on the linked image.
An addition needs its policy line and a reviewed lock diff. The ratchet
counts source sites. An allowance card admits a rise, and the coordinator
judges the totals once per step. An allowance card never silences a port
lock. A passing port gate never admits a counter rise.

Both `check` and `update` credit each identical move only to its destination
file and counter. Otherwise, existing production file counts cannot rise. New
production files start at zero exports, named C functions and function-pointer
fields. They can take other counts from a split within the old totals. Put
`#![forbid(unsafe_code)]` at file scope or explain the exception on the first
line with `// SAFETY(unsafe_code): This module owns the native allocation boundary.`
Give the actual reason in at least 16 characters. Keep existing forbids.
A reason cannot raise a budget.

Fixture counts can rise. A fixture with `unsafe`, `no_mangle` or `export_name`
needs a source reason explaining what it borrows and why it is host-only.
For example, a driver that lends one buffer could start with
`// SAFETY(unsafe_code): Only the host test driver lends the buffer for this call.`
Keep the reason even when removing the last unsafe use. The version 2
lock lists existing unannotated fixtures by exact path in `grandfathered`.
Any increase in unsafe tokens or exports in such a file needs a reason.
Adding the reason, removing the file, or removing its last unsafe use and
export retires the exception on the next update. The list can only shrink.

The scanner counts tokens before macro expansion. In a production file,
`unsafe` includes every site, including inline tests. A site counts toward
`unsafe_host` when a `cfg` on its item, statement, block, enclosing item
or file excludes it from every firmware profile for every owning crate.
All other sites count toward `unsafe_shipping`, including possible board
features and guards that depend on `cfg_attr` or macro expansion.
A host-only site cannot pay for a firmware site, even through a move or
replacement. Making a host-only site available to firmware requires an
`unsafe` allowance. The report separates unsafe blocks,
functions, function types, extern blocks, impls, traits and other uses. It
also measures distinct code lines, semicolons and the largest token count
inside an unsafe block. A fourth count, `bare_ops`, records compiler
warnings for unsafe operations outside those blocks in unsafe functions.
It is per crate in the C3 profile. The same Clippy run supplies both
counts. Pass its Cargo JSON lines with `check --clippy FILE` to verify
the compiler measurements. A source-only check retains the recorded
operation count. Export attributes and named `extern "C" fn`
definitions are separate counts. One function can contribute to both.
Field counts cover direct syntax, including wrapped types such as
`Option<fn()>`. Type aliases are not resolved. Test lines count code in
items and external modules whose condition mentions a test or oracle
feature positively and cannot hold in firmware with those features off.
The local dependency budget covers optional and target-specific
edges. Review changes to build selectors alongside the scanner. It cannot
judge FFI safety or expand arbitrary macros.

After a permitted change, run `update` and commit [the lock](../../scripts/idiom.lock).
This runs C3 Clippy too. A violation leaves the lock unchanged. The fast
source-only `check` also detects stale file records and retired exceptions.
Use `compare` for revisions with an older lock.

A family that has moved keeps its border in three checked files, as in
[test/settings_border](../../test/settings_border/check.py) for Settings.
[Files](../../test/files_border/check.py) uses the same [scanner](../../test/family_border.py) with its own three files.
The scope lists every file of the family and its session adapters. The
kernel manifest has one row for each shared kernel file with its class,
duty, callers and counts. The third file sets the limits of each group.
A unit can only lower the limits. When it changes a count in a kernel
file, it changes the row in the same commit. A limit rises only at a join
and only by what committed allowance cards admit. The join's hand-back
names each card.

Preview a cleanup from the repository root with
`python3 scripts/idiom_sweep.py safe`, `python3 scripts/idiom_sweep.py forbid`
or `python3 scripts/idiom_sweep.py clippy`. Each prints a diff. Add
`--apply` to write it, then run `(cd rust && cargo fmt --all)` and check
the C3 and host builds. The [sweep script](../../scripts/idiom_sweep.py)
limits edits to `rust/crates`. It uses reviewed scalar declarations with
a reason for each one. A safe call must work in every state. Lock release
requires ownership and stays unsafe. Clean modules get `forbid`, clean
parents of unsafe modules get `deny`, and their unsafe children get a
visible `allow`. The Clippy sweep uses complete machine-applicable
suggestions for selected lints. Rerun it to see nested suggestions after
the first edit. Check target-specific casts and control flow separately.

The release profile uses `opt-level = "s"` to balance code size and chapter-build
speed, with fat LTO, eight codegen units, and abort-on-panic behavior.
The decoder packages `miniz_oxide` and `xp-gif` use `opt-level = 3` in
[`rust/Cargo.toml`](../../rust/Cargo.toml) to keep inflate and GIF decoding within
their timing budgets. UI construction and input routing in `xp-ui` use `"z"`.
The same size level applies to `xp-layout`, `xp-core` and `xp-ffi`. Rebuilt
`core` and `alloc` use level 3. Other packages including `xp-display` keep
`"s"`. S3 shares these levels and speed attributes to keep a single profile.
Its Espressif compiler uses the existing Xtensa path without RISC-V flags. `xp-gif` is the local, dependency-free
package under [`rust/crates/xp-core/src/gif/decoder`](../../rust/crates/xp-core/src/gif/decoder),
reexported by `xp-core::gif`.
Functions that run once per laid-out line carry
`#[cfg_attr(target_os = "none", link_section = ".text.xp_line")]`. The C3 has a
16 KB flash cache, and the per-line code of the chapter build is larger than one
cache way. When the linker scatters these functions, some cache sets hold more
lines than they have ways, and they miss on every line. One input section keeps
the functions next to each other in `.flash.text`. Tag a function only when it
runs for every line; this does not change host builds.
Overflow checks retain the release default (off); hash arithmetic wraps
explicitly. Debug symbols remain in the ELF, not the firmware binary.

### Refreshing speed attributes

Fat LTO emits one xp-ffi machine-code object. Size optimization can make
frequently executed loops slower. The generated attributes protect
reader and UI paths. Leave the LLVM outliner at its default.

Run `python3 scripts/rust_speed.py` from the root to regenerate, then
`python3 scripts/rust_speed.py --check` to verify. The default host suite
also checks for missing and extra attributes. The input in
`scripts/rust_speed.tsv` uses the first line of each declaration, stripped
of indentation. For identical declarations include one row per occurrence.
Update the row when renaming or moving a function.

The generator also keeps a short list of functions selected by the X3 stack
audit and fixes inlining for specific call boundaries. A large helper inlined
into a caller can reserve space even on paths that never call it. Recheck
both linked X3 builds with [the stack audit](../../test/stack_routes/README.md)
after updating these entries. Keep the reference limits unchanged.

After a compiler update or major call graph change, refresh the snapshot
before regenerating. Profile the same actions on the baseline and size build
in the C3 emulator. Count guest instructions per action (lane) and attribute
them through the ELF's DWARF inline frames. Use the largest percentage
for each function across lanes, including inlined work. The original 92 lanes
covered boot, Files, book opens, chapter changes, turns, menus, dictionary,
viewers, screenshots and settings with built-in and SD fonts, AA on and off.
Include the following additional cases on every refresh.

* First and repeat JPEG and PNG views, in-book PNG, GIF and SD bookmarks.
* TXT open and turn. Generate mono and gray XTC with
  `test/xtc_diff/generate.py` and measure both open and turn at 480×800
  (region loop) and 528×792 (full X3 panel).
* Local 16 KiB HTTP upload and download, OPDS open and acquisition over
  HTTP and HTTPS, including TLS setup. Compare three-run medians and inspect
  the contributions of Rust, wolfSSL and the scheduler separately.

Apply these rules to the measured candidates.

* Record the control and size trial peaks as percentages. A function is hot
  at 0.3% in either run. The original size trial protected 50 functions.
* For the decoder trial with a separate fast loop, consider lanes
  that regress over 0.6% where the function takes at least 0.1%. Record
  the maximum extra exclusive instructions as a percentage of that lane's
  baseline total in `delta_pct` (zero if none). Select at 0.05%.
* Record the peak from the 0.1% trial for built-in turns with AA on and
  off, and Files, cold and warm opens with AA on. Add targeted repeat
  image paint to `targeted_pct`. Select at 0.05%. Keep the portrait span
  loop inlined in the paint function and recheck the repeat-view lanes.
* Keep `decoder` on both Huffman entry points. The explicit `inline(never)`
  on `decompress_fast` keeps its own optimization context.
* Check XTC load and paint in the size trial. Keep the full-panel
  `xtc_bytes` loop separate so its optimization does not increase the cost
  of the general region loop. Record the split loop's share in `size_pct`.

Review the diff and compare three-run medians, heap, pixels, display traces,
stack margins, native ports and release bytes. Include first and repeat
image views and SD bookmarks when checking for regressions.

### Offline crash decoding

For C3 firmware, the build script enables LLVM's `--force-dwarf-frame-section`
option so the Rust LTO object retains call-frame information in `.debug_frame`.
That section stays in the ELF and is not flashed. The script then removes
`.eh_frame` and `.eh_frame_hdr` only from that LTO object in a separate copy of
the Rust archive, using PlatformIO's RISC-V `ar` and `objcopy`. Other
`compiler_builtins` members retain their original unwind records. Cargo's original
archive, host builds, and all C++/framework archives remain untouched.

The filtered copy lives in `release/firmware/libxp_ffi.a`; it changes only when
its bytes change, so an unchanged Cargo build does not force a relink. The pinned
release profile produces one xp-ffi LTO object. The build fails if that assumption
changes, so a toolchain/profile update requires review of the filter.

The filter also handles older prebuilt libraries that retained unwind
tables under LTO. Rebuilt libraries can already omit those tables.

The filter is enabled only when the installed framework's `esp32c3/sdkconfig`
explicitly disables `CONFIG_ESP_SYSTEM_USE_EH_FRAME`. In the pinned default profile
(pioarduino 55.03.311, ESP-IDF 5.5.5), that option and
`CONFIG_ESP_SYSTEM_USE_FRAME_POINTER` are unset and
`CONFIG_ESP_SYSTEM_NO_BACKTRACE=y`. The RISC-V `panic_print_backtrace` therefore
prints a raw stack-memory window, rather than parsing `.eh_frame`; Crust's
`HalSystem.cpp` wrapper also captures a 1,024-byte stack window. Rust still calls
`abort()` on panic. C++/framework unwind tables, registration and panic handling
remain unchanged. A framework configuration without the explicit disabled
EH-frame option keeps the original Rust archive.

S3 remains on its existing build path: its `cargo +esp -Zbuild-std=core,alloc`
archive contributes no linked `.eh_frame` entries with the pinned toolchain.
The boot self-check compares Rust FNV-1a and CRC-32 against C++ and miniz and
logs the ABI version and result. It borrows a constant buffer and allocates
nothing. Future Rust allocations use byte-addressable internal RAM and must
have an explicit budget and failure policy; the allocator returns null on OOM.
Rust panics call C `abort()` to enter the existing ESP-IDF panic path.

## Rust size rules

See [image and memory checks](../../.agents/rules/hardware-resources.md).
Compare the linked firmware using matching paths and profiles.
Use the [image comparison](../../scripts/gate.md#attribute-image-size) to
separate changes in functions and data from call distances and padding.
[The symbol inventory](../../scripts/rust_size.py) counts symbol aliases once.
A small Rust entry point can move cost into shared callees or C++ adapters.
Archive size includes exports that the linker may drop.

For a Rust-only trial, first build `pio run -e gh_release -j 6` and save
its ELF, map and image outside the build directory. After editing Rust,
run `python3 scripts/relink_rust.py` in the same checkout. It runs the
project's Cargo build and unwind filtering, then repeats the link and
image actions in place. PlatformIO still scans libraries. The trial reuses
native objects without rebuilding them and skips the port gate. Use
a full build if headers, translation keys, native inputs, flags, SDK or
tools change, and for the integration budget.

Keep internal records naturally aligned. Read packed input through the
unaligned-copy boundary and check wire sizes and offsets. Inspect repeated
callback setup, copies and shared algorithms before adding inline hints.
Rust LTO cannot inline through separately compiled C++ services. Inlining
can also increase peak stack use on paths that skip the inlined body.
Check the linked routes and measure on each affected profile.

## Diagnostics

Diagnostics must preserve behavior and add no heap allocations. C++ owns the
`LOG_*` calls. The log level is one build setting, the `LOG_LEVEL` flag in
`platformio.ini`. Rust may read the same flag at build time, so that a release
image holds no text that it can never print. The printed lines stay the same. The reader's `book_owner` formats its migrated
load, cache, package, CSS, ZIP and TXT/Markdown diagnostics in Rust.
`section_owner` formats Section build and Section cache diagnostics through the
same log leaf. Both preserve the native messages' origin tags and levels. Their shared
non-inlined formatter uses a 256-byte stack buffer, checks
`XpEpubLeaves::log_enabled`, then synchronously
passes borrowed origin/message spans to `XpEpubLeaves::log` in
`xp_epub_session.h`. C++ emits them with `%.*s`, mapping severity 0/1/2 to
debug/error/info. Inflate allocation failures still use `inflate_oom_log`, which
calls the cold native `InflateStream::logAllocationFailure` helper to format
the message with native heap/PSRAM measurements.

`render_resources/logging.rs` formats the reader's nine render and timing
diagnostics with the `ERS` origin. Its separate non-inlined formatter uses a
384-byte stack buffer and the same `log_enabled`/`log` leaf path. The
[144-case parity test](../../test/reader_render_resources/README.md) freezes
these messages against the parent formatter.

This reader boundary does not change the rule for other modules: C++ owns their
format strings and origin tags.
When an event ends a Rust call, return a status or failure detail for C++ to log.
For events inside a call that continues, use one nullable, synchronous diagnostic
callback in the services/options descriptor: context, `event, a, b, c, d`, and
optional borrowed text slices with lengths. A null callback means silent.
The callback must not reenter Rust or retain pointers. Text is borrowed only for
the callback; use `%.*s` in C++ when it is not NUL-terminated.

Do not add callbacks on per-word, per-glyph or per-row success paths. Keep copies
needed only for diagnostics in cold, non-inlined helpers so hot stack frames do
not grow. For example, `Assembly::add_line` calls `diagnose_dropped_link` only
after a rejected link; that helper copies at most 48 bytes in
`rust/crates/xp-layout/src/chapter/assembly/mod.rs`.

When porting C++, inventory `LOG_*` statements before and after by counting
`(level, origin, format)` tuples, including duplicates. Restore each line for the
same event, or record why that event no longer exists. Document unavailable
arguments and borrowed-slice format changes. Compare emulator logs with upstream
for the same workloads, checking message text, values and occurrence counts.

Event tables and payload contracts live beside each relevant ABI block in
`rust/crates/xp-ffi/include/xp_ffi.h`; C++ mapping functions define the log lines.
Examples are `lib/Epub/Epub/parsers/ChapterPlatform.cpp`,
`lib/Epub/Epub/parsers/PackageDiagnostics.h`, `lib/Epub/Epub/css/CssPlatform.cpp`,
`lib/Epub/Epub/Page.cpp`, `lib/Epub/Epub/converters/ImageDiagnostics.h`,
`lib/PngDiagnostics/PngDiagnostics.h`, `lib/GifSupport/GifCommon.h` and
`lib/EpdFont/SdCardFont.cpp`.

## Hyphenation boundary

`Hyphenator` keeps the existing C++ interface and stores a Rust language id.
`xp_hyphen_language` applies the existing tag and ISO-639 alias rules;
`xp_hyphen_breaks` writes ordered UTF-8 byte offsets and insertion flags into
a caller buffer. An insufficient buffer returns `NEED_OUTPUT` with the full
required count and leaves the buffer unchanged. The header documents pointer,
alignment, length, and non-overlap requirements.

The core uses no heap allocation. It streams the legacy UTF-8 decoder and
limited Latin composition rules, retaining original source offsets. Pattern
lookup keeps the existing 160-byte augmented-word and 70-codepoint limits.
Long words still receive fallback and separator breaks, without imposing a
new input limit. Two deterministic passes count and emit results at the ABI.

The C++ adapter uses 157 local `XpBreak` entries (1,256 bytes): a 160-byte word
has at most 160 codepoints and the smallest 2/2 prefix/suffix limits permit
157 breaks. It allocates the returned vector at its exact size. Inputs with
more than 157 breaks use a checked temporary buffer and retry; this buffer
coexists with the result until the call returns. No scratch or input pointer
survives the call. Language selection remains externally serialized, as in
the C++ implementation.

`test/hyphenation_eval/golden-words.txt` stores raw words as hexadecimal bytes
(`-` means empty). `golden-breaks.txt` stores tag, fallback flag, zero-based word
index, and ordered `byteOffset:insertHyphen` pairs. These outputs were captured
from the original C++ engine before its removal, with `GoldenDump.cpp`.
The default compact fixtures contain 652 words and 15,648 break lists across
12 representative language tags and both fallback flags, plus a separate
31-tag language-mapping check. They retain separator and punctuation cases,
long words, CJK, combining marks, embedded NULs, and malformed UTF-8.
Set `XP_HYPHEN_GOLDEN_FULL` to the external full archive to verify all 43,471
words and 2,695,202 break lists, covering every corpus word and all 31 tags.
Both Cargo and the host C++ suite compare every selected output exactly.
See the [golden fixture guide](../../test/hyphenation_eval/README.md) for the
selection method, archive format and commands. Do not regenerate goldens from
Rust to make a failing differential test pass.

The host CMake build compiles the same `xp-ffi` static library and links it
into the hyphenation and line-breaking suites. The existing regression thresholds
also run through the C++ `Hyphenator` wrapper. The `HyphenationCommon` predicate facade was
deleted with the dead-code cleanup; `TokenBoundary` calls `xp_text_break_after_hyphen`
directly.

## CSS

`xp-core::css` owns streaming CSS parsing, bounded selector/style pools,
matching, and v19 cache records. `CssParser` keeps HalFile I/O and the existing
`.tmp`/`.bak` cache transaction. It feeds 512-byte chunks and releases Rust
storage on `clear()`; the chapter-facing `CssStyle` layout is unchanged.

The ABI uses `XP_CSS_WIRE_BYTES` (88), checked against the C++ decoder at compile
time. All pointers are borrowed for one call; handles require exclusive access.
An empty stylesheet still needs a final feed call. Cache output emits its header
then one source-ordered record per call, ending with zero bytes written.
Cache input accepts chunks and validates completeness on the final call.

The three pools keep the original caps and doubling schedule: 1,500 eight-byte
index entries, 32,768 selector bytes, and 256 interned styles. Styles use the
88-byte wire representation in memory. All pool and scratch allocations are
fallible; lookup allocates nothing. Parsing reports Partial after storage or
input limits; cache hydration reports LowMemory so the caller can retry.

Host CMake tests build the same Rust archive with a host allocator shim. See
[test/css_parser/README.md](../../test/css_parser/README.md) for oracle provenance,
wire-byte checks, and allocation-failure coverage. The cache version remains 19.

## ZIP directory boundary

`ZipFile` keeps its native interface and the state behind it: the `HalFile`,
the cached slim stats, the sequential scan position, and the last lookup. Its
adapter is `lib/ZipFile/ZipPlatform.cpp`. `xp-core::book_io::zip_index` owns
lookup, enumeration, cache population, and batch matching; `xp-core::zip` parses
ZIP records without allocation.
ZIP entries use `InflateStream`, backed by `xp-core::inflate`. SDK
ContentProtection reaches it through the `mz_*` compatibility adapter in
`lib/miniz`; the Rust PNG decoder calls it directly. The vendored
[miniz_oxide subset](../../rust/crates/xp-core/src/inflate/miniz/README.md)
shares one block parser, bit reader and match-copy loop between fast lookup
tables and compact canonical tables. It owns no buffers; callers supply decoder
storage and output history.

The Rust dictionary engine streams DictZip slices through four 8 KiB history
segments. It borrows HAL files and checked buffers from native code. Built-in
font groups decode through `font::runtime::Decoder` into Rust cache buffers.
Both paths use the existing compact SmallTables inflater.
`InflateReader`'s size and alignment are guarded because changing its footprint can
shift heap boundaries. See the [compact inflater checks](../../test/inflate_small/README.md)
for frozen outputs, malformed-input differences and recovery tests.

`ZipFile::indexServices` supplies synchronous seek, read, cache, and diagnostic
callbacks through `XpBookZipIndexServices`. `xp_book_zip_index`,
`xp_book_zip_populate`, and `xp_book_zip_batch` dispatch to Rust. In
`rust/crates/xp-core/src/book_io/zip_index.rs`, `Services::next` drives `Walker`
and the 46-byte central-directory reads; `Services::data_offset` drives the
30-byte local-header read; `Services::name` issues the entry-name reads. Rust
skips names that cannot match, and the native cache copies retained names. Input
pointers are never retained. A scan starting in the middle wraps once and stops
on reaching its original starting offset.

Extraction is Rust-owned as well. `xp_book_zip_memory` and
`xp_book_zip_stream` (`rust/crates/xp-ffi/src/book_io.rs:173,202`) dispatch to
`xp-core::book_io::zip_read` (`rust/crates/xp-core/src/book_io/zip_read.rs:74`),
which sequences lookup, rejects a failed seek to the entry's data offset, and drives
the stored copy, the method-8 deflate read, output allocation and
release, and the streaming early stop. The memory path reads deflate input
through a 1,024-byte buffer. Allocation and release, inflate, and the write sink
are still C++ callbacks that `extractServices` builds into `XpBookZipServices`
(`lib/ZipFile/ZipPlatform.cpp:60-82`), so buffers come from `malloc` at `:65` and
Rust only borrows them. `ZipFile::readFileToMemory` and
`ZipFile::readFileToStream` (`lib/ZipFile/ZipPlatform.cpp:387-405`) only build
the service records and forward those two calls.

`xp_zip_begin`, `xp_zip_request`, `xp_zip_next`, `xp_zip_local_request`, and
`xp_zip_data_offset` in `rust/crates/xp-ffi/src/zip.rs` are host-only test wrappers.
They are excluded from firmware builds and are not the production I/O boundary.

`xp_book_zip_details` drives EOCD scanning through `XpBookZipDetailServices`
(`rust/crates/xp-ffi/include/xp_book_residual.h:218-229`): `open`, `size`,
`allocate`, `read`, `save` (which stores the parsed EOCD), and `diagnostic`. It
keeps the last-1-KiB limit and searches backwards for the final signature with
room for the 22-byte record. The C++ adapter owns one checked buffer of at most
1,024 bytes until parsing returns. Directory operations borrow
`ZipFile::IndexContext`'s 256-byte name buffer. Names of 256 bytes or more are
skipped. Names match raw bytes: normalization remains with callers. Rust
`batch_match` computes the shared FNV-1a hash, searches the sorted targets, and
counts matches, including duplicate targets; C++ supplies deque access and
size-storage callbacks.

`test/zip_file/directory-golden.txt` was recorded from the C++ scanner at
`194016e7`, before replacement, using `RECORD_ZIP_GOLDENS=1` with `ZipFileTest`.
It covers every checked-in EPUB plus deterministic generated archives, including
large directories, name limits, extra fields, duplicate names, missing EOCD and
comments at the scan-window boundary. The transcript contains entry order/CRCs,
size batches, local data offsets, cursor state, and cached stats. Cached map
iteration is checked against the native map separately; its transcript list is
sorted because libc++ and libstdc++ have different iteration orders. Do not
regenerate this fixture from Rust. Run it with:

```sh
cmake -S test -B build/test
cmake --build build/test --target ZipFileTest
build/test/zip_file/ZipFileTest
```

The test-only wrappers in `rust/crates/xp-ffi/src/zip.rs` (`xp_zip_eocd_request`,
`xp_zip_eocd`, `xp_zip_begin`, `xp_zip_request`, `xp_zip_next`,
`xp_zip_local_request`, `xp_zip_data_offset`, `xp_zip_name_matches`) reject invalid
null/alignment/length arguments and offset overflow. Five of them carry
`#[cfg(not(target_os = "none"))]` (`:54`, `:67`, `:84`, `:111`, `:123`) and so
never reach a firmware build; `xp_zip_eocd_request` (`:24`) and `xp_zip_eocd`
(`:38`) compile for every target but no firmware code references them, so the
linker drops them from shipped images; `xp_zip_name_matches` (`:148`) is the
eighth, referenced only from `test/zip_file/ZipFileTest.cpp`. The shipping callback
ABI leaves pointer validity to the caller: `xp_book_zip_index`
(`rust/crates/xp-ffi/src/book_residual.rs:98-112`) null-checks only the services
record, then writes `output` unguarded, and `Span::bytes`
(`rust/crates/xp-core/src/book/residual.rs:94-100`) checks nothing, so callers must
pass valid aligned storage. Short local headers and failed seeks/reads fail
without parsing uninitialized bytes. The compatibility corpus does not define
results for the old scanner's unchecked short reads. ZIP64 and multi-disk
support are not added by this change.

## Chapter and section compatibility

The reader's `ReaderSection` in `xp-ffi::app::epub::section_owner` owns the
Section cache path, readable partial state and optional incremental build. Its
`BuildOwner` owns the Rust Chapter handle and a separate stable `BuildServices`
allocation for files, input, Section-time CSS, paths, anchors and page records.
Chapter is destroyed before those services. The reader calls typed Rust methods;
there is no native Section build object or `section_*` service table.

`section_cache.rs` shares cache reads and transactions with the cache-only native
adapter in `book_section.rs`. `lib/Epub/Epub/SectionPlatform.cpp` retains five
queries for ProgressMapper: page count, anchor, paragraph, list item and visible
text offset. It owns only its cache path and call-local file/scratch resources.
The section codec uses [the shared cache versions](../../.agents/rules/generated-files-cache.md#cache-file-format-versioning). Header flags preserve native
bool normalization; the image setting retains its original byte value.

A loaded partial remains readable while a rebuild has fewer pages. Suspension
commits completed pages and drops the Chapter; resume rebuilds from the start.
Committed-page reads use a separate local file; active-build reads restore the
writer cursor after loading a Page. `page_owner` allocates and decodes the reader
Page directly through FileSlot; the native `page_load` bridge is retired.
No mutable Section/build borrow may cross a physical callback. Resource access
and the book cache-lock order remain those of the session.

Page records grow in fixed 64-entry chunks and anchors in 32-entry chunks.
Existing payloads stay in place while the small pointer directory grows exactly;
all allocations are fallible. Anchor text moves into its completed record.
Do not replace this with a doubling Vec that overlaps large old/new LUT storage.
The four low-level record/offset exports used by the old native codec remain
host-only under `section-test`; `test/section_io/SectionTestCodec.{h,cpp}` uses
them to construct and inspect cache fixtures with the shared production codec.
The [actual-owner fixture](../../test/reader_section/README.md),
[Section I/O oracle](../../test/section_io/README.md) and
[anchor-bound cases](../../test/section_golden/README.md) cover builds, partial
recovery, interleaved reads, faults and cache bytes. Historical policy fixtures
use a named `LegacySectionServices` variant only under `app-test`; new owner
compositions must use actual ReaderBook/ReaderSection and install no legacy table.

The [section byte oracle](../../test/section_golden/README.md) captures the full
production Section serialization before migrating word storage or layout.
Its 312 cases cover every XHTML spine item in the 18 checked-in EPUBs under
three fixed font, viewport and setting combinations. Deterministic host metrics
make changes to word positions, source ranges, page boundaries and lookup tables
visible as byte differences. Image records use the production serializer too.

Run it before and after a paragraph-core change:

```sh
cmake -S test -B build/test
cmake --build build/test --target SectionGoldenDump -j 6
ctest --test-dir build/test -R '^SectionGolden' --output-on-failure
```

Keep the captured C++ goldens when porting code. The harness uses host adapters
for EPUB discovery, storage and font metrics; it does not replace firmware
builds, device/emulator comparisons, allocation measurements or OOM tests.
Paragraph storage and line layout are behind the Rust ABI. The paragraph-level
[layout oracle](../../test/section_golden/README.md#paragraph-layout-oracle)
checks every call against the original C++ trace as well.

`xp-layout::para::paragraph::Paragraph` owns the word arena and token storage.
The C++ `Paragraph` adapter embeds 64 pointer-sized, pointer-aligned words, with
compile-time Rust size/alignment checks and no separate handle allocation.
Arena/token buffers use the existing C++ nothrow allocation callback and retry
once after reclaiming for the failed request plus 8 KiB. The reader's
`section_owner/allocator.rs` calls `reclaim_caches` and `font_runtime::release`
directly; only legacy `Paragraph.cpp` / `ChapterPlatform.cpp` callers use
`MemoryManager::ensureFree`. Rust returns buffers to the matching release
callback. Link targets and temporary Rust vectors use
fallible `try_reserve` with the firmware's ESP-IDF global allocator.

Text chunks remain 2,048 bytes, with exact-fit chunks for larger words and a
65,534-byte payload limit. Descriptors start at eight slots and double, keeping
both descriptor arrays live only during growth. Each descriptor is 12 bytes on
C3 and 16 bytes on a 64-bit host. Non-tail text chunks retire when their live-word
count reaches zero; the tail remains available for appends. Suffix handles share
one release obligation with their original handle. An allocation failure leaves
the append output unchanged and existing word bytes valid. Rust tests inject
failure at every allocation in a multi-chunk growth sequence and check cleanup.

Token metadata is an internal Rust owner embedded in the paragraph.
Handles grow in 512-byte chunks of 64 entries; consumed whole chunks retire,
while the pointer table retains its capacity. Four byte arrays store style,
focus boundary, link id and size slot; a u16 array stores visible-offset deltas.
Two boundary flags share two bits per token. These arrays start at 16 entries
and double with checked sizes. They remain separate allocations so the largest
metadata request is the u16 array, rather than one large combined token vector.

For capacity C, these arrays use 6.25 × C bytes, plus 512 bytes per live handle
chunk and the handle-pointer table. Growth temporarily retains the old and new
buffer of the array being copied. Sparse rebases use two-word entries and a
doubling array; NFC source positions use 64-delta linked chunks (140 bytes on
C3). All storage belongs to one paragraph and is released at destruction; no
new process-wide cache exists. Failure can retain grown capacity but cannot
partially insert a token or shift source offsets. New text is released when
metadata insertion fails, and the paragraph latches its existing failure flag.
A failed hyphenation insertion leaves the original word intact.

Rust performs normalization/tokenization and owns visible-offset rebasing, NFC
source accounting, ruby text, link targets and size-slot font tables. Ruby metadata
uses 16-entry chunks (512 bytes each on C3), with a small fallible pointer table;
consuming a prefix releases whole chunks, and consuming all text releases the table.
Long annotation/target text has separate fallible byte storage; short text stays
inline. Rust executes measurement and bidi and owns loaded-font and cache policy.
Rust owns SD face storage and scoped file holders over native HAL leaves.
C++ retains TTF file/face resources and the shared bidi workspace and mutex.
Rust owns SD catalog/system policy. TextBlock is a borrowed
page view in firmware.
The ABI adds no rendering/storage service, task or synchronization.

## Paragraph layout

Rust owns the DP and greedy breakers, hyphenation candidate
selection and token splitting, line justification and positions, and line source
metadata. The algorithms preserve the original rounding, cost ties and fallback
order. Hyphenation calls the existing Rust engine directly. Production advances,
kerning, spaces, ruby adjustments and bidi word order run in Rust over native
font descriptors. C++ prepares fonts and handles dynamic glyph/kerning work;
host oracle adapters can still supply metric callbacks. Neither provider
callbacks nor metric callbacks may reenter layout or retain borrowed pointers.
See [native text measurement](#native-text-measurement) for the ownership contract.

The width cache owns 2 × N bytes initially and doubles only when a split needs
more slots. DP owns exact `int32_t[N]` and `size_t[N]` arrays (8 × N bytes on C3);
greedy has no DP scratch. Break indices grow from one pointer-sized slot and
double. Completed-line scratch uses one exact allocation for numeric metadata,
ruby spans, word offsets, visual order and sanitized NUL-separated text. For W
words and B packed bytes on C3, it uses `align4(W * (focus ? 14 : 11)) + 12*W + B`
bytes. The bounds are 10,000 words and 65,535 sanitized bytes, including NULs;
these are validation limits, not a guarantee that the device can allocate that
much memory. Rust bidi receives borrowed text and writes order indices. The
settings preview passes each completed line to the Rust page-byte builder. Chapter
assembly encodes the line and retains its links in Rust chapter storage
before scratch is released. Both sinks propagate destination allocation failure;
see [chapter ownership](chapter-pipeline.md).

Word/token storage, widths, breaks, numeric scratch and ruby chunks use the
paragraph allocator. Link/ruby byte owners, pointer tables and temporary vectors
use fallible Rust allocation. Lifetimes are paragraph-, layout- or line-scoped;
none is cached globally. Failed growth preserves existing values. Rust latches
dropped text so the section builder cannot commit missing text.
Tests cover DP allocation failure, width growth failure, split rollback, line
limits and failed line allocation. Verify layout against the captured C++
goldens:

```sh
cmake -S test -B build/test
cmake --build build/test -j 6
ctest --test-dir build/test --output-on-failure -j 6
```

## Reader book ownership

The ordinary EPUB/TXT/Markdown reader owns one `ReaderBook` in
`xp-ffi::app::epub::book_owner`. It owns the path, metadata bytes, cache file,
spine/TOC and size-window state, load-time CSS, package writer, ZIP/TXT resources
and protection loan. It calls the existing Rust parsing and cache algorithms
through native physical leaves; see [protected books](#reader-protected-book-boundary).
Paths and metadata are
byte strings; do not require UTF-8 or cap their lengths to fit an adapter.

The reader publishes a Rust-owned image extractor only after load succeeds.
The binding borrows the stable `ReaderBook` allocation and calls its stream
reader directly. It is detached before the book is dropped; sync can detach
and rebind it to the same live owner. Load-time CSS must be released before
this binding. Chapters, Bookmarks, Toolbar and progress/XPath mapping read the
same Rust book under resource access.
A failed size-window read returns an unknown result. Bookmark changes and mapped
sync/percentage navigation stop before mutation; ordinary progress.bin saves keep
the true spine/page/offset and need no mapped size. The chapter still builds and
renders when the popup size estimate is unavailable. The classic menu still opens,
without its book-percentage label; non-percentage actions remain available. Missing
footer/toolbar progress is not painted and rejects the input scene.
Screenshot and sleep information and reader.exit events retain
the last known percent for this book session, or 0 before the first successful query;
the reader keeps its internal unknown result. Silent bookmark save failures follow the
existing save-error convention and log an error.

Reader spine/TOC queries return failure on a short read, failed seek or allocation
failure instead of sending an empty row. Section preparation propagates this
failure before saving a section. The reader shows the existing index-failed popup,
keeps the book open, and restores the last successfully saved position when one exists.
Previous requests that cached page. Recovery inhibits automatic partial extension;
explicit Next at the cached watermark retries extension once in the same chapter.
Success clears the inhibition; failure shows the popup and restores the last saved
page without skipping unbuilt content. Successful chapter preparation and leaving
the book also clear the inhibition. Reopening the saved partial cache keeps it until
explicit extension succeeds. The menu and Back remain available. There is no idle
retry of the failed preparation; no incomplete section is saved.
TOC page selection rejects a partial result if any required metadata row fails.
Toolbar and status titles, Contents labels, and bookmark subtitles omit unavailable
text while publishing their controls. Lists cache that omission until a user action
rebuilds the affected window; a row failure is not command-buffer exhaustion.
Text selection or sync cancels before exporting incomplete metadata. Sync attempts
the true local progress save before cancelling for missing metadata; healthy
metadata-read and save ordering is unchanged.
A failed optional first-open text-reference lookup keeps the restored position
and continues loading; it does not invent a destination or close the book.

CSS discovery must visit every declared ZIP directory entry; names of 256 bytes or
more are skipped as before. A failed walk stops book loading before CSS parsing or
cache saving.

The shipping reader has no native book facade or book-open/load/getter table.
Normal host sessions use that same Rust ownership path. Native comparison
fixtures and KOReader sync borrow six `XpEpubBookBorrow` queries. The reader
drops its own book before starting sync. The sync child resolves the cache
directory once and opens a separate cache-only `ReaderBook` on first demand.
It uses the same metadata validation as Home. Rust maps the primary and
alternate records directly against that book under a single render lock and
framebuffer loan. Each rich-position retry opens its own section. The child
copies the selected position before the loan ends. Both the automatic pull
and the manual remote choice use the reader's progress writer with a page
count of zero and the optional visible offset.

For uploads, Rust prepares the rich position and filename. The native child
copies the title and author from the cache-only book. Extended metadata uses
one ZIP cursor for the container and OPF. Rust closes the source before the
child copies the fields and drops the parser before the sidecar read. Upload
waits for the draw before releasing the book.
On other returning exits the child destroys the facade before its book. A
nonreturning silent restart reclaims both.
Home and Sleep use the shared Rust load transaction with the cache path
resolved by `Epub`. Sleep builds missing metadata and skips CSS. Rust converts the
cover with the same file and codec services as Home, using the panel dimensions,
crop mode and gray thresholds for sleep. It releases protection before closing
the metadata file and returning to native painting.

Library rebuilds use the Rust book owner directly. EPUB metadata uses Home's
cache validation. On a miss, one ZIP stays open from the container through the
metadata-only OPF pass, with no protection setup or cache build. XTC and XTCH
use the Home parser without loading chapters. TXT and Markdown keep their
filename titles.
Book-owner logs use the leaf described under [Diagnostics](#diagnostics).

Image failure reset, RAM-cache release and decoded-cache eligibility run
directly in Rust. Lazy extraction streams 8,192-byte chunks into an inline,
pinned HAL file through a storage-only native sink, then flushes and closes it.
A failed stream removes the partial file. The `.px2` format and cache validation
rules are unchanged. Image decode selects formats in Rust and calls the shared
Rust pipeline operations directly; JPEGDEC remains the native physical decoder for JPEG.
Normal host fixtures also use this image path; they inject source streams and storage
operations, and observe lifecycle events after the Rust operation completes.

`ResourceAccess` precedes the cache lock, then storage. A cache row read releases
its guard before invoking a sink; the decoded row owns its bytes for the
synchronous callback, which may reenter another query or stream. Do not hold a
Rust mutable borrow across a native callback. Clipping and recents adapters lend
string views to synchronous stores, which copy into their final fields.
No metadata view survives the call. Rust owns one bookmark record vector,
its exact JSON encoding and the Kindle text export. Whole-file reads and
temporary-file replacement remain native HAL transactions under the original
StorageLock. `storage_read_file` constructs the SDK string in caller-owned
stack storage and returns borrowed bytes. Rust consumes them before calling
`storage_read_release`; no native read callback calls a Rust sink.
`storage_write_file_atomic` takes encoded bytes.
Whole-file HAL operations check readiness and emit SDK diagnostics directly;
the reader log leaf has no raw-byte mode, and file-open leaves have no readiness
flag. Despite its name, the write leaf is not power-loss atomic: the SDK removes
the destination before renaming the temporary file. A rename failure followed
by cleanup can leave neither file. The port preserves
that inherited behavior; a failed save does not always preserve the old file. The
bookmark filename convention is unchanged. Files uses the Rust clipping store
when moving a book. Bookmark sync still uses `BookmarkUtil`. XTC shares
the Rust progress transaction with EPUB. Sync retains
`ProgressFile` and `EpubReaderUtils::saveProgress`.

Book cache v10, CSS cache v19, Section cache v68 and the target's
`std::hash<std::string>` path convention are unchanged. The native path-hash
leaf uses the equivalent borrowed `std::string_view` hash, avoiding a temporary
string allocation. Target hash parity is verified with the pinned C3 and S3
toolchains under emulation, not on a physical device. The
[reader lifecycle tests](../../test/reader_lifecycle/README.md) distinguish actual
owner/facade compositions from historical synthetic service fixtures.

## Reader persistence and service boundary

Rust owns the recent-book rows, JSON codec, pruning, ordering, metadata,
finished-book path replacement and save decisions in `settings/recent.rs`.
Home and EPUB use that store directly. Startup, Library and the other readers
use `xp_recent_store.h`. Library borrows NUL-terminated fields until the next
mutation and takes RenderLock for removal. The store mutex serializes access
through the file operation. The native leaves provide HAL storage, a String
buffer, locking and diagnostics. None calls Rust.
Progress keeps the existing open/write/flush/close/remove/rename sequence and
error messages, including the inherited remove-before-rename power-loss window.

The app state container stays C++-owned. The Rust reader and sleep driver
use the state record codec and control save ordering. The sleep driver saves
between plugin delivery and activity exit. The native power lock and network
remain live across the write. Settings saves run synchronously.

Before the reader closes, Rust snapshots the account, path and position.
If the reader moves a finished book, the pending path follows it.
After the reader closes and the sleep screen is on the panel, a successful
sleep join lets [Rust](../../rust/crates/xp-ffi/src/app/epub/progress_sleep.rs)
reopen the book from cache and map the pending position under the render lock.
The book and any framebuffer loan end before upload. A failed load
clears the pending request without rebuilding the cache.

The reader and sleep share the [Rust sync exchange](../../rust/crates/xp-ffi/src/app/exchange.rs).
It probes the extension server and reuses one 32 KiB buffer for bookmarks
and reading sessions. A clipping failure still allows both extensions and
suppresses the progress GET. Rust builds the progress URL and drives the
protocol over a borrowed native HTTP session. Upload takes the C3 render
lock and lends the progress records until Release. Rust takes the pending
book once, checks the account, hashes the filename or file samples and
closes the optional clipping transport before probing extensions. Rust
checks the account again after the primary GET and sends progress only for a
missing or no newer remote position. Release precedes radio shutdown.

Reader time decisions call the Rust time service directly. Native callbacks
supply the clock, floor storage, SNTP setup and wait operations. State-path
reads return borrowed strings without a Rust sink. Document-ID sampling and
result storage stay in Rust; native primitives perform file and digest operations.

The [persistence checks](../../test/reader_persistence/README.md) compare actual
Rust orchestration with the existing native facades, including every serialized
write failure, and check progress I/O and time-service event order.

## XML events

`xp-core::xml::Parser` owns incremental XML state. Feed a byte slice, drain
`next()` until `NeedInput`, then offer the unconsumed suffix. `feed` copies at
most 1024 new bytes per call and reports the number consumed. Its `final` flag
applies when the entire offered slice was consumed. Events borrow parser
storage until the next operation. `xp-ffi` exposes the same driver contract
through `xp_xml_*`; the header documents span and handle lifetimes.

Ordinary native `Epub` consumers use the C++ `PackageParser` Print adapter for
container, encryption, OPF, nav and NCX, feeding `xp_pkg_pass_*` document handles.
The reader's `ReaderBook` owns its package passes directly and uses the same core
parsers and cache algorithms. Rust `epub::facade` drives the
parsers, manifest lookup and CSS paths; `epub::cache` owns the cache build state,
spine/TOC record serialization, book.bin v10 layout, LUTs, cumulative sizes and
ZIP size preparation. `xp-ffi::book_cache` owns cache reads and size windows.
`BookMetadataCache` owns the Rust cache handle; document passes borrow it and
must be destroyed first. `PackagePlatform.cpp` implements the shared native
facades and resource adapter, retaining HalFile ownership, buffered I/O, ZIP
access, string/deque storage and the size-window lock for those native owners.
The [reader book owner](#reader-book-ownership) has its own scoped native file and
cache-lock leaves. The borrowed facade belongs to the sync child or an explicit
native comparison fixture. Reader sessions never retain one.
See the [package oracle](../../test/package_golden/README.md) for parity checks
and their limits.

The reader's `section_owner::driver` owns the Chapter and input buffer directly.
Dictionary and Details fragments use `section_owner::definition` with the same
Rust input and table readers. Both drivers feed XML in 1,024-byte steps and
own finalization and stop checks. The native host fixture still calls
`xp_book_parse` with its own buffer and receives the packed status, error and
line number. Only Rust accesses the active semantic state.
Anchor membership and commit decisions, entity-buffer growth, image-cache
suffix/counter selection and byte-versus-Page output selection also live in Rust.
It restores `&name;` for the existing HTML entity lookup in text only, reusing
the checked read buffer.

`ChapterPlatform.cpp` implements the parser facade and native leaves: HalFile,
renderer and framebuffer loans, buffer allocation, native string/vector/deque
storage, Page decoding and diagnostic formatting. The private resource base and
reserved semantic-pointer slot preserve the 300-byte parser allocation on C3
and S3; they do not own a second allocation. This native wrapper remains for
`DictHtmlPages`; the reader uses its Rust build services instead. Direct table
measurement helpers are declared only in
`test/chapter_html_slim_parser/ChapterTestAbi.h` and linked with `chapter-test`;
shipping code uses the internal table driver. The separate `xp_book_jpeg` path
retains its existing boundary.
KOReader XPath resolution uses `xp_sync_xpath_*`. Its Rust state consumes XML
events directly in a local pull loop so it can stop dispatch
immediately at a match and retain comment, PI and CDATA text-node boundaries.
A match first delivered during finalization still returns empty, as the old
driver rejected the aborted final parse. SDK OPDS, OpenSearch and XML catalog
parsers use the Expat API adapter in `lib/expat`, backed by `xp_xml_*`; the
Expat C parser is retained only in `test/vendor/expat` for host oracles.
The shared Rust core preserves raw qualified names, original byte positions,
UTF-8/UTF-16/Latin-1 decoding and the vendored GE=0 entity rules; it does not
perform HTML entity expansion.

The parser retains an incomplete token, open element names, entity names and
DTD attribute declarations. Input, decoded-token, event and attribute scratch
buffers reuse their capacity. Comments retain only their original source bytes;
the scanner keeps a dash count and normalizes that source buffer in place for
the borrowed event. Latin-1 reserves space for UTF-8 expansion in the same
buffer. Only input storage grows with a comment; it adds no comment-sized
decoded-token or event allocation. Scratch capacity from earlier tokens may
remain, and vector growth can temporarily retain both old and new allocations.
Long tokens grow through `try_reserve`; there is no fixed tag/attribute truncation. Limits are allocator capacity and Rust's
addressable vector size, rather than a 1024-byte token limit. All Rust-owned
allocations are released with the handle; C++ never frees event spans. The
host ABI test injects allocation failures at successive allocation sites and
checks cleanup. The streaming test feeds 2 MiB of text and CDATA without
retaining the document.

Run the vendored C++ oracle and consumer/cache checks separately from the
existing host suite:

```sh
cmake -S test/xml_oracle -B build/xml-oracle
cmake --build build/xml-oracle
ctest --test-dir build/xml-oracle --output-on-failure
cargo test --manifest-path rust/Cargo.toml -p xp-core
```

`test/xml_oracle/README.md` documents the committed oracle format and fixture
provenance. Rust test data is translated from those JSON goldens by
`test/xml_oracle/rust_fixtures.py`; changing the Rust implementation must not
regenerate the C++ expectations. The XML-name bitmap preserves the vendored
Expat character set and license; `test/xml_oracle/name_tables.py` reproduces it.
Native CMake suites share `test/cmake/xp_ffi_host.cmake`, which builds a host
archive in the CMake build directory and supplies allocator adapters.

## KOReader XPath compatibility

KOReader compatibility is checked by `XPathGoldens` in the main host CTest suite.
`test/koreader_xpath_resolver/README.md` documents the pre-port public-method
outputs for every repository EPUB spine item and the boundary fixtures. The
resolver strips prefixes without changing element case and retains its existing
codepoint counting and whitespace-anchor rules. The XML core emits literal line
endings separately, splits CDATA text before closing brackets, and defers retry
of an incomplete token until the available input doubles (or input is final).
These details matter because a whitespace-only callback cannot supply an anchor.
They do not establish parity for every possible Expat callback fragmentation or
its parsing-status flags.

The C++ Print adapter retains one `XpSyncXPath` handle per forward scan and
releases it on normal completion, parse failure or an early match. Rust owns
the XML parser, path and sibling containers, visible-text counters and result.
Parser and XPath state share one checked allocation; growing containers use
fallible reservations. The XML retry state consists of a byte count and a
boolean; no event queue is allocated. Rust allocation failure returns an empty
XPath, and the host resolver test injects failures at successive Rust allocation
sites to verify cleanup. The C++ facade still constructs the returned strings;
their allocation behavior is not covered by that injection test.

## SDK XML compatibility

`lib/expat/ExpatCompat.cpp` implements the Expat API subset used by the pinned
SDK without modifying SDK sources. It owns a Rust handle, callback pointers,
user data, line/error state and a reusable checked `XML_GetBuffer` allocation.
Only OPDS needs that extra input buffer (up to 1,024 bytes per write); direct
`XML_Parse` callers feed borrowed input. The adapter releases both allocations
in `XML_ParserFree`. Stop requests latch until the active callback returns.

This is not a full Expat replacement API. Namespace mode, DTD callbacks,
resumable parsing, explicit encoding overrides and byte-index queries are not
implemented; adding a new SDK caller requires reviewing its API use first.
The original declarations and error strings retain their Expat licenses.
Global `XML_GE` and `XML_CONTEXT_BYTES` firmware flags are unnecessary; the
Rust parser supplies the fixed GE=0 behavior. The host baseline explicitly
retains both flags so comparisons use the former firmware configuration.

`test/expat_compat` checks the SDK feed, OpenSearch and XML catalog parsers
through the adapter. It compares complete public results, errors and line
diagnostics with pre-adapter goldens across 30 inputs and six chunk schedules.
The Rust OPDS and catalog comparisons still use vendored Expat.
Focused tests cover C++ and Rust allocation failures,
buffer ownership, long writes and callback cancellation.

## HTTP transfer boundary

`xp-ffi/src/http_transfer` owns HTTP transfer/resume, URL/header policy and WiFi guard ordering; `HttpDownloader` retains the native consumer interface, and the Rust OPDS browser calls `http_transfer::opds` directly.

The [HTTP ABI](../../rust/crates/xp-ffi/include/xp_http_transfer.h) lends one request whose text, body and callbacks expire before the transfer returns; its five descriptors provide SDK socket/TLS/parser operations, HalFile operations, radio get/set, native `std::string` storage and diagnostics. Log strings stay in `src/network/HttpTransfer.cpp`; Rust selects the diagnostic events and their order.

## Shared text helpers

`lib/Utf8` and `CjkBreaks` retain their C++ signatures and delegate to
`xp-core::utf8` and `xp-core::text`. Rust owns the single Latin/Vietnamese NFC
table, algorithmic Hangul composition, character categories, and CJK break
rules. Hyphenation uses the same table with its original smaller pair subset;
paragraph splitting uses the shared Hangul predicate. The two constexpr token
flag formulas remain in the C++ header to preserve compile-time callers.

Text helpers allocate no Rust storage and retain no pointers. C++ owns returned
strings and exact-sized offset vectors. Allocating NFC emits into the existing
C++ string, retaining replacement-character expansion for malformed input;
in-place NFC instead preserves uncomposed raw bytes and never grows its buffer.
Absorbed-offset callback failure still returns an empty string. The permissive
encoder and incomplete-at-byte-zero truncation behavior are preserved.

The [text oracle](../../test/utf8_compose/README.md) describes exhaustive
codepoint checks and composition/corpus coverage. Run it together with the
existing UTF-8, combining-mark, token-boundary, Korean, hyphenation, layout and
Section tests when changing these helpers. `VisibleTextUtils` remains in C++.

## Paragraph layout boundary

Rust owns paragraph words, token metadata, links, ruby annotations, size slots,
style, line breaking and line extraction. The C++ paragraph adapter embeds the
Rust state and supplies a native font provider, preparation callback and
completed-line sink. Host synthetic renderers retain synchronous metric callbacks.
Words retain the existing 2 KiB arena chunks; token source ranges retain NFC and
hyphenation provenance. Allocation failure latches dropped text so the section
builder rejects incomplete output.

A line borrows packed NUL-separated text, word offsets and numeric arrays until
the sink returns. One fallible allocation holds the line metadata, ruby spans,
order indices and text; it is released immediately after the sink returns. The
settings preview uses `app/epub/text_preview.rs` to measure the pane, feed
the sample, pack both visible copies and validate the decoded arena. The
activity owns one byte array and lends its span to the painter. A cache miss
prewarms the new font before releasing the previous array. Plain dictionary
selection uses the same page-byte builder. Chapter assembly also writes
Rust-built page records. Loaded pages lend immutable TextBlock views
from their arena. Owning TextBlocks remain only in host codec/layout fixtures.
See [chapter-pipeline.md](chapter-pipeline.md) for
those ownership and cache boundaries. Rust computes direction and visual word
order using the existing C++-owned shared workspace and mutex. Host callback adapters retain the
borrowed-span contract without reconstructing temporary word-string vectors.

The sink may query paragraph scalars, including the number of remaining lines,
but must not mutate or destroy the paragraph. Renderer callbacks cannot reenter
it. The layout implementation releases its mutable paragraph borrow before
calling the sink. No line span survives that callback. The `advance` callback
receives nonempty text with a readable NUL at `data[len]`, excluded from `len`;
other span callbacks are length-bounded and have no such guarantee. Returned
word/ruby spans remain borrowed until paragraph mutation or destruction.

Native `chapter-trace` builds record the original paragraph layout fields from
Rust through a host-only sink. Firmware supplies no trace sink. The chapter
operation instrumenter excludes the explicit style writes that replaced C++
reference mutations, preserving the original observations. The allocation
failure test first counts a successful parse and then checks allocation budgets
until the first successful parse; it no longer assumes all Rust owners fit within
128 allocation requests. Dedicated ruby tests fail each chunk allocation and
check cleanup, and link tests force the C++ destination allocation to fail.

Chapter semantics and assembly access the current Rust paragraph directly;
the page sink only crosses into C++ for the operations described in the
[chapter boundary](chapter-pipeline.md).

## Native text measurement

Production paragraph/chapter layout and `GfxRenderer` measurements use
[`textm::native::Engine`](../../rust/crates/xp-core/src/textm/native.rs).
Rust executes measurement rules, resident font-table reads, bidi shaping and
word ordering. The Rust loaded-font registry owns family/style slots and fallback
IDs. C++ font facades query this owner. One Rust `FontCacheOwner` holds the
built-in bitmap cache, decoder and scan/prewarm state. Rust owns SD faces,
per-style storage, loading, registration, eviction and catalog/system policy.
Rust also owns vector source storage, face lifetimes, registration and cache policy;
C++ supplies the non-owning FreeType/HAL operations.
[`GfxRenderer::textProvider`](../../lib/GfxRenderer/GfxRenderer.cpp) obtains the
Rust registry provider, which supplies style descriptors and dynamic handlers.
SD glyphs that are not resident and TTF glyph/coverage/kerning work still use
those handlers.
The [paragraph binding](../../lib/Epub/Epub/Paragraph.cpp) and
[chapter sink](../../lib/Epub/Epub/parsers/ChapterPlatform.cpp) leave the
production per-word metric callbacks null. Host synthetic renderers and
differential tests retain the callback backend.

Each synchronous engine keeps a temporary, stack-owned cache of two family
descriptors (272 bytes on C3), borrowing tables rather than copying or owning
them. A generation change invalidates the cache before the next table loan.
Registration, fallback changes, SD preparation/rebuild/eviction/release/reload
and dynamic TTF operations must invalidate descriptors when tables can change.
Every table loan ends before a handler that can mutate storage; handlers return
copied metrics. The longer built-in table walk excludes SD and dynamic handlers.
See the engine's safety contract and
[`FontTableGeneration.h`](../../lib/EpdFont/FontTableGeneration.h).

This generation is an invalidation signal under the existing serialized font
owner, not thread safety for font access. Owners must remain live and serialized
through layout/measurement; callbacks cannot reenter the engine. On the
single-core ESP32-C3, the linked `__atomic_fetch_add_4` helper from ESP-IDF
`components/newlib/src/stdatomic.c` saves the interrupt mask, disables interrupts
for the increment and restores the mask (`esp_stdatomic.h`); Rust reads the
aligned word with a relaxed atomic load. This does not serialize table loans
against a concurrent free. The bidi mutex protects only bidi storage.

[`BidiUtils`](../../lib/MiniBidi/RustBidi.cpp) owns the existing lazily allocated
3,072-byte workspace and mutex. Rust borrows it exclusively through
`xp_native_bidi_acquire/release`, holding the lease while visual text is used.
Rust supplies the workspace size and alignment to the native allocation leaf;
value initialization zeros the scratch bytes without calling back into Rust.
An allocation or contract failure releases the lease and retries on the next use.
Reordering scratch, shaping and anchors overlap only when their lifetimes do
not; visual UTF-8 reuses dead logical-character storage. Measurement and drawing
share this workspace and add no visual-string allocation. The small C++ bidi
wrapper also serves dictionary and selection callers. Keyboard layout and
image replay determine paragraph direction in Rust. They borrow the same
font registry as Wi-Fi for ink width, layout advance and line height, using
the full byte span even for an unterminated cursor prefix. Rust paints each
key on both the live screen and replay. It uses the App text painter for
labels and the SDK's static masks for Shift, Delete and the language switch.
The SDK still supplies layout rows and key data.
Those native wrappers use the shared compile-time workspace constants in
`xp_ffi.h`; Rust checks them against its actual layout during compilation.
They do not call Rust for workspace metadata, including on warm reuse.

The EPUB section builder reads line and codepoint metrics directly in Rust.
Its build services retain the paragraph metrics across parser yields. The
registry provider and SD span preparation borrow the app's loaded fonts.
The section owner destroys the chapter before releasing its build services.
On catalog firmware, builtin variant selection and readiness checks use the Rust
loaded-font registry; SD fonts use the Rust SD catalog. Non-catalog builds retain
the native variant/readiness callbacks. Clipping advance and selection ascent
use the Rust font owner. The build script derives builtin IDs from
`lib/EpdFont/BuiltinFontIds.h`. Host oracle tables keep their scalar metric callbacks behind
test guards. Rust selects the publication hyphenation language and mirrors only
the resulting ID into the existing native cache for chapter/Definition clients.
This one-way write neither allocates nor calls back into Rust.

Catalog firmware reads raw reader settings from native state, then selects the
loaded SD/vector family or nearest builtin size in Rust (lower size on a tie).
A snapshot requested without font resolution leaves its font ID zero. The shipping
render-spec path uses the same Rust resolver before reading compression and the
remaining raw native fields. Settings serialization stays native.
Native font-ID consumers remain in `CrossPointSettings::readerRenderSpec`,
`DefinitionPayload`, `DictHtmlPages`
and `TextSettingsPreview`; their retained paths still use `getReaderFontId`.

Reader paragraph allocation uses a static Rust allocator table. It borrows the
existing native table for zeroed, null-on-failure allocation, paired deletion
and diagnostics. Rust retries after evicting render, SD mini and (on vector
boards) vector caches, in SDK sink order, stopping at the same reported-byte
target. Persistent
advance tables remain live. Legacy native paragraph callers retain the SDK
allocator. Adding or changing a renderer memory sink requires updating both
paths until the legacy native allocator is retired.

The production paragraph metric table points directly to the Rust font provider.
The legacy chapter/definition table in `ChapterPlatform.cpp` still uses a native
provider adapter.
Shared application translation resolves strings in Rust after querying the current
native `language` field; this is a one-way native state read, not a physical leaf.
The reader-path goal does not require moving language ownership. Width and line
height read the borrowed Rust font owner. Their
legacy callbacks remain only in host oracle tables. TOC row prewarming also stays
in Rust, including the virtual ellipsis row used by truncation. SDK component
measurement and painting still use the synchronous native target interface.

The [bidi differential](../../test/bidi_diff/README.md),
[font-table differential](../../test/font_diff/README.md),
[measurement differential](../../test/textm_diff/README.md) and
[real-font text/drawing oracle](../../test/text_golden/README.md) cover these
boundaries. The section oracle uses a synthetic renderer; its semantic metric
records are not counts of production cross-language calls.

## Native glyph drawing

`xp_native_draw_pixels` consumes placements from `textm::draw::walk`, using
the same ligature, scaling, fixed-point and font-table rules as measurement.
Horizontal drawing shapes bidi text; rotated drawing preserves its existing
unshaped, unscaled behavior. `xp-core::glyph` resolves borrowed bitmap views and
paints pixels, including clipping, orientation, gray planes and coverage scaling.
Standalone scaled glyphs use `xp_native_draw_scaled_pixels` for their advance and
bilinear scaling. Cached pages use the same Rust glyph painter through the
page render entry below; loaded text data belongs to the page arena.

C++ font facades dispatch preparation and cache work to Rust. SD and vector
containers belong to the Rust owner; native HAL and FreeType objects occupy
pinned slots whose lifetimes Rust controls. The renderer lends the selected
`EpdFont::data` pointer slot, bitmap-source view and exclusive
framebuffer or strip target for one synchronous run. Rust resolves resident
built-in/SD and decompressed page-buffer bitmap hits directly. Built-in misses
use the inline cache and decoder in `font::runtime::FontCacheOwner`, with the
existing Rust SmallTables inflater. Rust supplies SD views, bitmaps and miss
recovery, including absent-ID SD loading. Vector callbacks enter the Rust family
owner, which invokes native FreeType leaves for physical work. The source view
is refreshed after miss recovery.
Generation changes invalidate borrowed sources; no table or bitmap loan survives
a callback that can mutate its owner. The EpdFont owner stays live and serialized;
callbacks cannot unregister it, reenter drawing or change the target geometry.

There is no glyph-run allocation or new permanent buffer. Each placement is
painted before the next query. The
[glyph differential](../../test/glyph_diff/README.md) documents bitmap-view and
target contracts. `NativeCache` includes a drawing test that frees
the consumed glyph array and replaces the data slot inside emission, then checks
subsequent placements and pointers. The original public/private text and drawing
archives cover rendering; run `test/text_golden/mutation_check.py` with a dedicated
CMake build directory to verify independent rejection of pixel and advance changes.

## Reader Page ownership

`xp-ffi::app::epub::page_owner` owns one fallible DEFAULT-domain allocation per
reader Page: an eight-byte target header followed by the immutable decoded arena.
It uses the shared `xp-core::page` probe and in-place decoder. Rust queries borrow
arena records for each call; they do not retain resolved native views.

Session metadata outlives the rendered Page, so `page_owner::Metadata` copies
only its footnote and link records into two exact-size buffers (288 bytes per
footnote and 264 per link, at most 13,056 bytes). Replacement clears old targets
before allocation; failure leaves both counts zero. ResourceAccess guards these
buffers. Shutdown closes the Rust render resources, then releases links before
footnotes. The historical C++ metadata class exists only in host tests.

EPUB status drawing is composed in Rust. `reader::status` formats counters and
places the progress, battery, clock, bookmark and title; `text_run` uses the
existing Rust font provider and glyph painter directly. The native `status_facts`
slot supplies settings/theme measurements, the active battery style and the
battery/RTC HAL values. It does not measure or draw text. The physical target loan
is shared with page painting; the composer reads the font owner's scan flag after
that loan because the page snapshot deliberately omits it. Scan passes still
write the battery tip and bookmark pixels, matching the retained native painter.
A failed whole-book size query omits the percentage and whole-book progress bar;
chapter counts and chapter progress remain available. An unreadable chapter title
omits only the title. Neither failure rejects the page or prevents progress saving.

A title uses local fallible `SmallZ` storage. Up to 15 bytes fit inline before
truncation; truncating a 13–15-byte title can allocate 17–19 bytes including NUL
because the shared helper reserves room for an ellipsis. Longer titles reserve
their byte length plus four once and reuse that buffer for truncation candidates.
The buffer dies after each paint, replacing native title/candidate copies without
adding retained session state. Allocation failure omits only the title. Counters use a 32-byte
stack buffer and u32 formatting with half-even percent rounding. Book percentages
normally span 0–100; battery input is u16. Finite magnitudes beyond u32 saturate
before formatting, without pulling in a u128 formatter. Battery
percentage is sampled once and reused for its icon and text; the clock is formatted
once per paint. Native height helpers still read settings separately, so the facts
are not an atomic settings snapshot. The native status painter remains for
XTC and the settings preview; old EPUB fixture callbacks remain test-only. See [status comparisons](../../test/text_golden/STATUS.md).

The session's inline `render_resources::PageResources` owns the frame, plane and
scratch buffers, optional strip storage and idle-prewarm scope. `ResourceAccess`
keeps each resource borrow within the existing render-lock scope. Storage is
initialized member by member at its final address; callbacks never borrow a
complete mutable session or frame.

`FrameLease` borrows the Page until rendering finishes. Cleanup frees owned
scratch, MSB and LSB buffers, detaches the source, clears the plan and image-window
loans, closes the prewarm scan and releases the image cache. Rust then drops
the Page. Session shutdown releases reusable strips and idle prewarm before Page
metadata. The typed `FontScan` loan carries its explicit font owner through begin,
finish and end. Shipping Rust calls these cache operations directly; host physical
leaves use `XpEpubFontScan` with `xp_font_frame_begin/finish/end`. Native physical
leaves perform drawing/display operations. The buffered selector ends its font frame in Rust.
The retained host oracles still use the native `PrewarmScope`. For Details band recording,
Rust checks the page fonts and scans into a disposable row. Rust ends the font frame
after releasing the installed bands. A native guard does the same for detached replay.
The [Text Settings owner](../../rust/crates/xp-ffi/src/app/epub/children/text.rs)
keeps a native preview arena and popup for one visit. See the
[render-resource checks](../../test/reader_render_resources/README.md) for
production compositions and the explicitly retained parent oracles.

The [reader selection child](../../rust/crates/xp-ffi/src/app/epub/children/clip.rs)
takes up to three pending Pages after its popup and owner allocations succeed.
Word positions and text borrow their decoded arenas until the child copies
the result or cancels. The same Rust child borrows a Definition window from
its suspended parent and restores the page and word index of each handle.
Rust footnote and lookup owners hold their single reader Page directly.
Footnote copies its href while that Page is live. Lookup releases its Page
before opening Definition. None of these transfers copies a decoded arena.
See the [Page owner checks](../../test/reader_page_owner/README.md) for the real
codec/consumer compositions and their host-only limits.

## Page rendering

The Rust EPUB owner calls `page_render::direct::paint` as a Rust function,
using its decoded arena and a synchronous physical target loan. Footnote and
lookup page views use the same direct path. The buffered settings preview
enters that painter through `xp_page_paint`. On C3,
[Text Settings](../../rust/crates/xp-ffi/src/app/epub/option_popup/text_settings.rs)
records the caption and borrowed preview page in the list plan. The [list presenter](../../rust/crates/xp-ffi/src/app/epub/children/text/view/replay.rs)
keeps the frame installed while Rust publishes the hit map and
requests the refresh. Replays borrow the existing commands and receipt.
An open popup submits its selection through the same row loan as the reader.

The [Details preview](../../rust/crates/xp-ffi/src/app/epub/details.rs) borrows
the first styled page. Its buffered path reads the live font and paint target
for each pass, as the definition viewer does.
Each physical strip is a separate pass. The pinned Rust page-resource owner
holds plan recording/replay state and detaches all page/plan/source loans before
releasing their storage; no native page-service table or plan-routing callback
is involved.
[`page::render`](../../rust/crates/xp-core/src/page/render.rs) walks the records
and draws text lines, rules, borders, backgrounds and drop caps. It controls word
offsets, focus splits, ruby and SUP/SUB shifts. Rust owns image cache,
placeholder, extraction and polarity policy. Typed native file operations and
the JPEGDEC physical leaf receive
paths and dimensions rather than a Page or image index. Inline native file
storage is pinned before placement construction and stays at that address
through its destructor. The image extractor borrows the Rust reader book directly.

Prewarm scanning batches visual codepoints in a fixed 192-byte Rust buffer,
flushing at line, font or style boundaries and when full. Rust resolves the
canonical style and records scan text directly in its font-cache owner.
Redirected SD residency borrows UTF-8 spans in at most 191-byte batches and
calls the Rust SD owner directly, without a native string copy. The synchronous render borrows existing font and framebuffer
storage; page traversal adds no heap allocation. Prewarm and bitmap misses use
the cache operations described above.

Clip selection reads positions and source ranges through borrowed page views.
`TextBlock::render` and `PageLine::render` no longer exist. Use the
[page oracle](../../test/page_golden/README.md) for page records and pixels and the
[preview and selection oracle](../../test/line_render_golden/README.md) for those
consumers' pixels and selection geometry.

## SD font and XTC parsers

`xp-core::sdfont` parses `.cpfont` headers, style directories and intervals,
validates glyph extents, decodes kerning/ligature fields, and parses filename
sizes. These parser calls borrow bytes and allocate no storage. `sdfont::load`
owns loading and shared-interval reference counts. `sdfont::{parser,owner,io}`
own stable faces, per-style storage and scoped physical handles; `control` owns
the loaded list and family name. The renderer's explicit font owner holds one
shared-interval registry and invalidates generation before table mutations.
`sdfont::catalog` owns discovery records; `control::reader_font`,
`control::update` and `control::variant` own reader font IDs, selection and
variants. Reader/chapter callbacks
use the explicit Rust font owner. Web font and settings routes derive ordered
family/size choices in Rust; native consumers copy and label borrowed results.
Firmware builds enable `sd-font-catalog` and `XP_SD_FONT_CATALOG` together.
PSRAM builds also enable `vector-fonts`; Rust owns vector sources, face lifetimes,
registration, the five-entry variant LRU and caches. Native startup/UI drivers
and Rust EPUB/XTC callers execute typed font effects synchronously, preserving
save/unload/load order. The inherited settings-save callback re-enters settings serialization, whose
native settings and JSON loans are disjoint from reader state. Vector selection, loading and cache policy call Rust directly;
the native vector provider is retired from firmware. One Rust policy derives
selectable sizes; native settings consumers only copy and label the returned
choices.
No SD catalog/control/load/variant policy re-enters through a native effect.
The `7bab9148` native face/cache/manager/catalog implementations are preserved in
`test/sdfont_legacy`; older oracle snapshots remain in other test directories.
Their obsolete C declarations and callback descriptors are isolated in the
host-only `test/sdfont_legacy/abi` headers. Rust oracle exports require the
existing `app-test` feature and are absent from firmware builds.

C++ supplies the physical operations in
[`xp_sd_physical.h`](../../rust/crates/xp-ffi/include/xp_sd_physical.h), paired
allocation domains and diagnostic formatting. Native chapter prepare also
borrows the explicit owner address through `xp_native_chapter_font_owner`;

`xp_native_sd_font_view`, `xp_native_sd_font_resident_slice` and
`xp_native_sd_font_bitmap` remain only in the named host oracle adapter
`test/sdfont_legacy/gfx_sd_oracle.inc`. The
`xp_native_sd_font_load` provider is absent from firmware on both C3 and PSRAM
profiles; Rust loads absent SD and vector font IDs directly. Historical host
fixtures retain the provider behind test guards. The native allocation/free/diagnostic
leaves remain in `lib/EpdFont/SdCardFont.cpp`. The non-owning vector stream read
adapter is in `lib/hal/VectorFontPhysical.cpp`; it borrows Rust-selected prefix
bytes and a pinned HAL file and never calls Rust. See the
[SD font differential](../../test/sdfont_diff/README.md) for compatibility limits.

`sdfont::pool` owns resident glyph/bitmap buffers, prewarm and retention policy,
advance tables, mini kerning/ligature tables, coverage, overflow and statistics.
The Rust face lends exclusive slots and a synchronous service descriptor for each
call; callbacks cannot reenter the pool. Rust chooses allocation sizes and release
points through paired C++ callbacks: resident buffers use the existing
PSRAM-preferring allocator, scratch uses ordinary arrays. Cache operations can
allocate fallibly; unlike parsing, they retain buffers across calls. Views expire
when their cache owner mutates or releases storage. The
[historical pool differential](../../test/sdfont_pool_diff/README.md) checks ordered I/O,
allocation lifetimes, retention under heap pressure and failure recovery.

`font::cache` keeps the existing eight built-in page slots, hot decompression
buffer and glyph scratch buffer. Its allocation failures and release order are
covered by `test/font_cache`. `xp-ffi::font_vector` owns source storage, registered
families and variant selection; `xp-core::font::vector_owned` controls lazy face
initialization, glyph quantization, kerning, cache growth and eviction. Its
`registration` module publishes stable registry slots. Rust owns the cache buffers
through the existing font allocator and preserves its abort after a successful
preflight. C++ supplies eight FreeType physical leaves in
`lib/hal/VectorFontPhysical.cpp`. Sources and pinned HAL slots outlive every
borrowing face; registry entries are invalidated before family destruction.
`test/vector_font` compares the Rust owner against frozen native oracles using
real FreeType bytes, allocation traces and manager behavior; its lifetime tests
cover registration, shared sources and pressure loans.

`xp-core::xtc` interprets XTC/XTCH headers, page tables, metadata and chapter
records, and XTG/XTH page headers. Home uses the Rust XTC owner for progress
and thumbnails. The native reader facade and Home share the cover transaction
in `rust/crates/xp-ffi/src/book_io/xtc.rs`. It reads the first page through the owner and
uses the existing Rust BMP writer. C++ supplies the HAL file handles, checked
pixel buffer, directory operations, task delay and diagnostics. The
[XTC differential](../../test/xtc_diff/README.md) covers the parser compatibility cases.

## Image pixel pipeline

`xp-core::image` owns image scale/crop planning, row selection, grayscale and
alpha conversion, Bayer dithering, framebuffer writes, streaming 2-bit pixel
cache packing, and header dimension probes. `xp-core::png` owns PNG decoding and
BMP conversion; `xp-core::gif` exposes the local `xp-gif` decoder and BMP converter.
Both feed rows directly into the Rust pipeline. JPEGDEC remains the C/C++ decoder.
Native consumers own HalFile input/output and renderer targets. The reader owns
its pinned file lifetimes and cache I/O callbacks in Rust. `xp-core::assets`
owns image render/cache policy, JPEG-to-BMP conversion, framebuffer screenshot
packing and QR layout. In `app/screenshot.rs`, Rust chooses the screenshot
source, writes the BMP and requests FAST, a one-second delay, restoration and
HALF. Native code lends the displayed rows or framebuffer under the render
lock. It closes the HAL file and releases rotation scratch before lending the
feedback frame. The Rust page-image path in `page_render/images.rs` draws
placeholders and preserves polarity. Native code supplies typed file operations,
the extraction write sink, JPEGDEC operations and logging. Rust
selects PNG, GIF and JPEG by extension and calls the existing Rust operations directly. Two
pinned inline file cells lend source and cache handles; callback tables point to
Rust functions and retain no byte spans. Cache byte formats are unchanged.

PNG uses synchronous `xp_png_dimensions`, `xp_png_render`, `xp_png_bmp` and
`xp_png_sleep_header` calls. GIF uses `xp_gif_inspect`, `xp_gif_frame` and
`xp_gif_bmp`. Callbacks and contexts stay live for the call and cannot reenter;
input reads and output writes retain no byte spans. Target callbacks lend
exclusive framebuffer memory, and I/O callbacks preserve that loan. Decoder
rows stay within Rust. On the reader path, PNG/GIF callbacks also stay in Rust;
storage, clock, yield, heap, logging and the JPEGDEC operations below call native leaves. Other
consumers retain their native callback tables. PNG BMP conversion can borrow exclusive aligned scratch through the
C++ BuildScratch facade; Rust neither frees nor retains that loan.

The reader owns its JPEG pipeline inline and supplies Rust callbacks to the
unchanged `xp_book_jpeg` sequence. JPEGDEC and its file callbacks stay native;
its block callback is the one retained native-to-Rust continuation. Native facts
and Rust row state use disjoint storage during that callback. Cleanup closes the
JPEG file, aborts/drops the pipeline, then frees JPEGDEC, including decode failure.

Native consumers use the `xp_image_*` lifecycle in `xp_ffi.h` with caller-owned opaque storage. After a
successful init, call prepare once, optionally begin the cache, submit rows,
finish once, then destroy exactly once. Destroy also aborts an unfinished cache.
JPEG prepare is a no-op but follows the same lifecycle. The C++ adapter keeps
its RenderConfig, renderer and callback context alive until destruction. Row
and palette spans borrow decoder/context memory for one call. A target callback
lends exclusive framebuffer memory until the next target callback or the ABI
call returns; cache I/O callbacks must preserve that loan and cannot reenter.
Target geometry is physical, byte stride is explicit, and placement is logical;
compile-time assertions tie renderer modes and orientations to the ABI values.

Rust allocates PNG/GIF decoder state, reusable rows and conversion buffers
fallibly and releases them on success or failure. GIF keeps its 256-byte gray
palette with decoder storage. There is no per-row allocation. JPEG framebuffer
decoding needs no additional row buffer. JPEG-to-BMP conversion
owns an MCU buffer, output row and optional smoothing/scaling/dither buffers;
all are released at the end of the call. The shared Rust image owner retains
cache chunks and its path/read window until `xp_assets_image_reset(true)`. Clearing
render failures permits retry on the next page render without releasing that
window. Reader PNG and JPEG continue without caching when cache creation fails; GIF
fails as before. The reader no longer allocates a GIF converter object at decode
dispatch, so that allocation can no longer report an unsupported format. The
build-time probe also selects formats and calls the shared dimension decoders in Rust.
When both stream probes fail, the fallback extracts once in 4,096-byte chunks, then
tries the cached dimension probe up to three times with 50 ms between failures.
Native image converters and `ImageDecoderFactory::getDecoder` remain for native
cover and parser adapters (`lib/Epub/Epub/converters/ImageDecoderFactory.cpp:18`,
`src/activities/util/DetailsSurface.cpp:62,165`,
`lib/Epub/Epub/parsers/ChapterPlatform.cpp:271`).
QR bitmap callers own the output storage and must supply a non-null
pointer with the capacity returned by the plan call.

JPEG conversion buffers and the page cache window/chunks retain their former
default C++ allocation domain.
On X4 Pro, the narrow `xp_assets_platform_*` leaves use paired malloc/realloc/free
with DEFAULT caps (3), so the configured 4 KiB PSRAM preference applies. Rust
chooses allocation sizes, fallible growth and release points; failed growth
preserves the old allocation. C3 keeps its accepted internal allocation path.
The global Rust allocator is unchanged. Event numbers and diagnostic payloads
are documented at the asset ABI in `xp_ffi.h`. The
[PNG compatibility checks](../../test/image_golden/PNG.md) and
[GIF compatibility checks](../../test/gif_support/README.md) document consumer
limits, malformed-input rejections, corrected decodes and allocation-failure tests.

The image writer narrows its byte offset to 16 bits
(`rust/crates/xp-core/src/image/frame.rs:122`). On a full target, offsets
above 65,535 can wrap and put pixels in the wrong place. Check larger panels
separately and follow the [display rules](../../.agents/rules/display.md). The [image oracle](../../test/image_golden/README.md)
records decoder rejection as well as successful output and verifies framebuffer,
cache, and target-query parity against the pre-port C++ implementation. A
successful header probe alone does not establish that the decoder accepts an image.

## Native Rust port gate (default X3)

The port check rejects new native references back into Rust and new unlisted
Rust-callable imports. Run it on matching default-X3 build outputs:

```sh
python3 scripts/check_rust_ports.py
```

Every default-X3 PlatformIO firmware build runs an independent validation action
after its object/archive inputs, before any link or cached ELF restoration. It
also runs on an up-to-date build that does not link. `custom_rust_ports = enforce`
stops the build on violations; `report` prints them and allows the build to
continue for an explicitly requested audit. Running a toolchain directly or a
build that does not execute PlatformIO's post script bypasses this hook. Other
boards are not covered.

Roots are the Rust archive's undefined symbols defined by native objects and
all slots in six shipped tables: EPUB, App, Wi-Fi, network modes, CatalogWindow
and Runtime. The legacy fixture table exists only under `app-test`
(`rust/crates/xp-ffi/include/xp_app.h:258-274`).
`XpAppRuntime` has 27 static relocations and seven explicitly declared patches;
the size, header field count, relocations and patches must agree. Native
function/data-section relocations form a reference graph. Rust is only an archive
symbol table: no Rust code or linked instructions are analysed. Symbol names
such as `xp_native_*` do not determine language.

[`policy.txt`](../../scripts/rust_ports/policy.txt) holds these contracts:

- `import`: every direct root, including clean ones, with a signature/ownership
  reason. A new native helper taking a Rust callback cannot enter silently.
- `callback`: function-pointer or callback-struct parameters of table slots and
  direct imports, detected from the preprocessed ABI headers. Opaque signatures
  and pointer retention still need inspection when an import changes.
- `dispatch`: a named native caller and a stored function or specific vtable
  method, including startup-created theme/panel objects and eviction sinks.
- `rustfill`: the native callers of each field in a Rust-filled table. Stable
  `Struct.field` targets represent Rust-private functions without compiler hashes.
- `physical`, `inherited`, and `deferred`: exact root/target permissions.

`ports.lock` records sorted root/target pairs. `dynamic.lock` records each named
native table/vtable slot that reaches Rust, including slots outside the root
closure, plus the declared Rust-filled tables. Both reject additions and stale
entries. Declared port tables and Rust-filled tables use header field names, so
retiring a field does not rename survivors. Other tables, including vtables,
use indices relative to their own symbol; virtual-method reordering still needs
an explicit mapping. File-local symbols include their object path; addresses and
internal lambda names are absent. A new root/target pair cannot reuse a physical exception;
a different Rust caller using the same root remains invisible. A table entry
that points directly to a Rust function also appears as a reference; it is not
by itself a Rust/native/Rust execution chain. The summary
counts pairs by class and owner. “Common path clean” means no inherited/unowned
pairs remain, not proof of execution reachability. See the [lock format](../../scripts/rust_ports/README.md).

This is a **reference check, not an execution proof**. Taking a vtable address,
infeasible branches, weak definitions and unlinked native objects can over-report.
The runtime bindings remain manual: project objects have no RTTI hierarchy, so the checker cannot infer
which stored pointer a particular function invokes. A new use of an existing hot
slot can still escape when its caller has no dispatch contract. A new callback
assigned to BSS at startup can also escape even when its target is new:
`dynamic.lock` tracks static hot slots, not every runtime assignment or caller.
Review the store and invocation together. Changes inside
Rust, callback lifetime, opaque pointers and previously unseen startup stores
need a separate check.

Prebuilt archives and ROM bodies are not walked. Weak `compiler_builtins`
fallbacks are excluded only when target `nm` finds a strong native runtime
binding that the default link resolves first. Native LTO sections and non-ELF32
RISC-V objects fail explicitly. x4pro/Xtensa remains **not determined**.

The [reader chain audit](../../scripts/reader_chain_guard/README.md) traces
linked Rust callers, native calls and tail jumps, first Rust returns and
unresolved indirect sites. Run it on demand with a matching default ELF and
map. The default host lane runs `reader_chain_guard` to check live source
bindings and synthetic graphs without a firmware build. The port gate owns
route permissions and slot locks.

### Reader forwarding ports

Shipping EPUB code calls the BLE runtime owner directly for status, chapter-build
release, settling, heap occupancy, paint completion, switch-off and connection requests. The
native `radio_peer` slot only copies the linked device name and address. Host
oracles retain their original callbacks under `app-test`; the production adapter
is tested by `reader_direct_relays`, which compiles the shipping `ports.rs`
against stub owners.

Plugin subscription queries borrow the native eight-entry table only for the
synchronous Rust predicate. Refresh and queries remain on the app task; the
reader neither retains the pointer nor caches subscription results. Render specs
resolve their font through the existing settings snapshot, compute compression
in Rust, then read the remaining raw settings. The snapshot still uses a native font resolver.
No new allocation, cache or persistent state is introduced.

### Reader plugin events

The shipping EPUB/TXT reader formats open, session and exit variables in Rust, then calls
`xp_plugin_emit` and `xp_plugin_append` directly. Native `event_codec` and
`event_append` only construct and destroy JSON/file resources in pinned caller
storage and return their synchronous callbacks. The codec keeps the same shared
sequence and cached boot nonce for reader events, `sleep.enter` and native emitters.
There is no new event queue or persistent state. Payload fields, string values,
0–100 exit percent and size limits retain the [plugin event contract](../plugin-events.md).
Existing decimal formatting, JSON escaping, newline and short-write rollback are
checked by the outbox/file-trace fixtures. The [XTC session](../../rust/crates/xp-ffi/src/app/epub/xtc.rs) uses
the same Rust reader event functions.

The event and append scratch bounds are 24 and 12 pointer words, aligned to eight
bytes; native compile-time assertions check both contexts fit. Rust pins the
storage before construction and destroys it after the synchronous owner returns.
Existing JSON, serialized-line and path allocations retain their lifetimes.
Only native codec/file callbacks are returned; the Rust append continuation calls
the Rust policy directly and does not pass through the generic native emitter.

`plugin_reader_events` compares complete native/mixed outboxes and file traces
for open → session → exit → sleep, including one shared nonce/counter,
eight subscribers, oversize lines, failed opens and short writes. The shipping
branch of `reader_direct_relays` checks dispatch to the Rust event owner.
Pre-existing injected EPUB emit fields and their native EPUB adapters remain under
`app-test`/`XP_APP_TEST` for lifecycle oracles; those specific fields
and bodies are absent from firmware.
The port gate checks references, not arbitrary runtime
callback stores; linked-image and physical SD failure checks remain separate.

After a Wi-Fi join, the Rust owner saves the last network under the render
guard and releases it before calling `xp_plugin_drain_all`. Native transfer
and sync callers use the same driver. It shares one delivered-line budget
across subscribers.

Before sleep, Rust flushes the retained activities, reads the current reader
snapshot and emits `sleep.enter` through the same codec. It checks the queues
only when disconnected. An existing connection or a matching queued event
triggers the shared sleep network check, which still rejects a Bluetooth
stop timeout. Only a successful check starts the four-line drain with four
HTTP attempts and a 15-second cooperative deadline. After partial delivery the
driver writes the untouched suffix back to the queue.

The driver borrows the subscriber table, native strings, HAL file access and
SDK transport through `XP_PLUGIN_OUTBOX`. The outbox, delivery and exchange
contexts occupy pinned stack storage with bounds from `xp_plugin_contract.def`.
Rust reads the manifest and checks token and config paths before reading
them. For each line it selects the first matching handler and expands native
request strings in token, config,
metadata, timestamp, ID and event-variable order. It checks metadata and
download paths, saves a renewed token and retries once even if the save fails.
Only the token carries over to the next line from a completed request.

A toast is the deepest call of the loop task. `replay` therefore returns at
a delivered line with a toast, which ends the delivery and exchange contexts.
`drain_file` draws the toast with only the outbox on the stack and calls
`replay` again from the next line. The toast still appears before the next
request and before the queue file is changed. The expanded message and the
metadata stay in the outbox until the toast is drawn, so the heap in use at
that moment did not change with this split.

After a successful download rename, Rust removes the backup, notifies the
sleep image cache and checks the Library book filter. For books it borrows
`dirtyServices` to mark the index before showing the toast. A failed install
keeps the line and the rest of the queue for the next drain.

The catalog calls `xp_plugin_catalog_credentials` before browsing and
after a rejected request. Rust reads the flat config before the token.
On a missing token or a 401/403 with a password grant it reloads the
config, borrows the catalog's template expansion and TLS session, and uses
the same bounded exchange as replay. It releases the response and request
before saving. The catalog adopts a new token and retries only if the save
succeeds. The Rust plugin catalog owner runs the picker, device-code flow and
download UI (`rust/crates/xp-ffi/src/app/catalog/plugins/binding/screen.rs:595`);
`src/activities/plugins/PluginPhysical.cpp:53` supplies only the native storage, settings, event and
transport leaves. During subscription refresh Rust reads the event names,
connect flags and metadata requirements from each borrowed manifest.

For buffered and file requests, `xp_plugin_exchange` disables Wi-Fi power
save after the cancellation check. The SDK pushes chunks synchronously, so
each sink borrows the Rust size check for one call per chunk. It retains no
callback after sending. The file closes before Rust decides whether to remove
a partial download. The temporary client is destroyed before Rust restores
the radio mode and reads a minted token. The separate streaming web relay
keeps its own guard.

### App-loop HAL calls

The shipping app loop calls the existing Rust power, tilt and frontlight policy
directly. Native context getters borrow the existing HAL state and copy its
physical service callbacks for one synchronous call. They do not allocate, retain
a context or create a second state object. Power changes keep the existing mutex
and Wi-Fi check; tilt updates consume the activity flag while preserving pending
forward/back events. Frontlight output reaches the SDK only when the on state
changes, including the zero-brightness case.

The idle-slice loop runs in Rust with wrapping millisecond arithmetic. Its raw
native input sample reads the physical power button first and skips ADC reads
when it is pressed. Sampling does not poll or consume the debounced input frame.
Runtime keeps the same 34 pointer-sized slots: `idle_wait` → `raw_input_sample`,
`power_saving` → `power_context`, `tilt_update` → `tilt_context`,
`frontlight_state` → `light_state`, and `frontlight_set` → `light_output`.
`runtime_direct_hal` compiles the shipping adapter with the actual Rust HAL
modules and recorded physical callbacks with exact call-order assertions. Existing injected host callbacks remain
under `app-test` as test fixtures; no hardware tilt/frontlight result is inferred
from these host tests. Input mapping and BLE delivery are described below; sleep
orchestration and settings serialization remain separate owners. Native
`HalPowerManager::setPowerSaving` and `HalFrontlight::setOn`/`setBrightness`
entries still reach the same Rust HAL policy.

### App-loop input calls

The shipping Rust driver polls input in five ordered steps: native SDK poll,
direct Rust HAL edge update, native haptic feedback, direct Rust `input_polled`,
and native long-press reset. The mapped snapshot reads the resulting frame
without polling again. Native transfer loops keep `MappedInputManager::update`
with the same order and deferred Home-action delivery.

Mapped queries receive the current Rust Home action explicitly. The reader
caches only the native input-source table address. Its Rust service adapters
create a short-lived query context, call the native mapping/gesture primitives,
and consume pending tilt events directly in Rust, only when reader policy asks
for them. No frame, Home result, or tilt result is cached. The native query must
not retain that context or drain navigation. The C++ `RustActivityAdapter`
input sampling uses the no-Home snapshot overload
(`src/activities/RustActivityAdapter.cpp:89`), while Rust reader and XTC owners
pass the current Home action explicitly. Both call the shared Rust Home/tilt
policy.

Runtime replaces `input_mapped_snapshot` with `input_mapped_query` and
`input_shared_power_mode` with `input_poll`, without changing its slot count.
EPUB replaces `input_services` with `input_sources`; facts and snapshot queries
take an explicit Home argument in their existing slots. The raw source table
reuses `XpUiReaderInputServices` with `XpEpubInputQuery` as the synchronous callback
context. `runtime_input_native` and `runtime_input_shipping` test those boundaries.
The old injected host signatures remain test fixtures, not shipping policy.

The native feedback step still calls Rust haptic policy when `FREEINK_CAP_HAPTIC`
is enabled (`lib/hal/HalHaptics.h`). The port check cannot establish the
behaviour of SDK internals, stored hooks or ROM.

### App-loop BLE calls

The shipping loop calls the Rust BLE state machine directly after one live native
Wi-Fi observation. Screen changes call its stop/admission entry directly. Native
radio, clock, logging and existing task primitives remain native services.
The BLE state machine still reads enablement every pass; disabled cancellation,
retry/rearm and same-next-tick enable behavior are unchanged.

BLE delivery constructs the existing application events in Rust. Startup cache
release tries the existing render lock and calls the shared Rust font owner;
it never waits for a renderer that may itself be awaiting BLE startup. The
native speed callback publishes the existing atomic hold flag before Rust applies
the shared HAL power policy. Startup only reads immutable app bindings and uses
the existing render/power synchronization; it does not borrow loop input state.

A cold restart helper checks sleep precedence before reading the live light
state, arms the existing reader RTC target, draws the translated loading popup,
waits 50 ms and requests reset. Native primitives own the RTC fields and reset;
Rust owns this sequence. Native non-BLE maintenance restart callers retain their
existing adapter. The shared loading popup is composed in Rust through the styled
text run; native code supplies only theme facts and physical refresh.

The reader paints page-load, empty-chapter and out-of-bounds messages through
the same styled Rust text run, intersecting the screen clip with the existing
target clip. Message selection, bold font, centering and y position are unchanged.
Reader menu rows measure wrapped height in Rust. The [App command painter](../../rust/crates/xp-ffi/src/app/text_paint.rs)
fits and paints resolved labels with the same Rust text run. [Rust](../../rust/crates/xp-ffi/src/app/header.rs)
also paints buffered Home and reader list and QR headers. The [button-hint painter](../../rust/crates/xp-ffi/src/app/hints.rs)
uses that run for App and EPUB footers. Native chrome supplies prepared bands
and prepared label sequences. The three theme layouts remain shared with Home, settings, keyboard
and dialogs. The reader theme sampler returns native constants only. Rust reads body line height
from its font owner before composing the sampled theme. Saved clipping highlights also remain in the reader and can run on
page turns; they are not an unreachable path.

Runtime replaces `ble_tick` / `ble_before_screen_change` with `wifi_active` /
`ble_restart`, preserving its 34 slots. The shipping BLE Host and Services tables
lose their release/delivery/restart callbacks. Injected app and BLE oracle
callbacks remain explicitly under `app-test` / `XP_APP_TEST` as test fixtures;
there is no retained native application delivery/restart/cache relay body.
`runtime_direct_ble` compiles the actual shipping adapters, and
`runtime_ble_native_phases` compiles the shipping restart-phase lambda against
stub RTC/reset state and checks phase order, light payload and magic. The existing
C3/S3 BLE oracles still cover the shared state machine. Physical pairing, radio
IRQ timing, restart display retention and frontlight restoration require device
checks; host fixtures and the port-reference gate do not prove them.

## Reader protected-book boundary

See the [LCP limitation](../crust-differences.md#lcp-protected-books).

The Rust reader probes every book for an encryption manifest before checking its
file type. It calls the Rust ZIP, package, wrapped-key and trusted-time code
directly, and owns the loan decision and error mapping. Missing ZIP end records
and manifests without a supported AES method retain their existing plain-book
classification. The manifest existence check uses an inline HAL file and does
not retain its name, so neither wrapper allocation nor name reservation can
misclassify a protected book as plain. Once a manifest is found, failure to read
or parse it returns `cannot read encryption manifest`. The inherited native ZIP
scan failures (SD open/seek/read, missing or invalid directory, and EOCD buffer
allocation failure) still classify as plain; they remain a separate hardening
item, not evidence that the book is unprotected.

Native primitives hold the SDK container index, protected stream, AES transaction,
and existing device-secret mutex/cache. Caller-owned temporary storage keeps the
index SD handle open through key reading and the loan check. AES cleanup still
happens when key reading returns. Rust clears its temporary content-key copy on
every normal return (aborting panics reset the device without running Drop).
The reader takes a concrete native handle after the loan check. Taking or
discarding the index releases its SD file even if handle allocation fails.
The handle owns the SDK book and its session key until close, then releases
the stream file. Only native EPUB callers use the virtual `ContentDecryptor`.

Cache reclaim calls the shared Rust pressure sequence in native sink-priority
order: 50 render glyphs, 60 SD mini-cache, then 70 vector glyph arenas when
compiled in. Native `CROSSPOINT_VECTOR_FONTS` follows `BOARD_HAS_PSRAM`. The Rust
build also enables `vector-fonts` on C61 (`scripts/build_rust.py:79`).
The stream opens its SD handle before reclaim. Persistent SD advances are retained.
The named physical continuation is the SDK protected byte stream, including
`lib/miniz/src/MinizCompat.cpp` calls to `xp_inflate_*` and its synchronous byte sink.

Home runs the same unpublished load transaction with cache building disabled
and CSS skipped. It validates TXT and Markdown caches and keeps only the cover
href and any open protection handle. On an EPUB cache miss, [Home](../../rust/crates/xp-ffi/src/app/epub/book_owner/source_cover.rs)
reads the package directly, keeps the protection handle through any retry and
runs the JPEG, PNG or GIF converter against borrowed files. Cover Grid uses
the same path without probing the cache. Cached thumbnails, sleep covers and
TXT companion images use the same Rust transaction. `openProtectedBook` remains
for native sync. The [protection tests](../../test/reader_protection/README.md)
exercise the shared reader and cover paths.
No key format, protected-book error text or persisted book data changes here.

## Reader document identity

The Rust reader calls the shared twelve-sample KOReader plan directly and owns
its sample buffer, terminated lowercase MD5 text, and session-event lifetime. The
`document_io` boundary holds a HAL file and SDK MD5 context in bounded caller
storage. It performs one physical operation per call and never calls Rust.
On success the HAL file closes after the hash diagnostic and before the session event;
reset still follows emission. If there is no subscriber or the session is too
short, the reader skips file I/O.

The remaining native `KOReaderDocumentId::calculate` serves reading history,
non-reader callers and the differential oracle. The `xp_sync_samples`
export remains for that helper; the EPUB and XTC session events call Rust directly.
The app-test `document_id` adapter is a host fixture.

Healthy reads produce identical IDs and operation order, including empty files
and a final sample shorter than 1 KiB. The plan uses the file size captured once
at open and skips offsets at or beyond that size. A failed seek, negative read,
or incomplete requested sample now produces no ID: the existing
no-ID session path emits nothing and resets accounting. Book loading and reading
continue; no ID is cached, and the next worthy subscribed flush tries again.
This deliberately rejects the native helper's partial digests on short/zero
reads or failed seeks. The native helper rejects negative reads before adding bytes to MD5
(`lib/KOReaderSync/KOReaderDocumentId.cpp:55`).
The [document-ID test](../../test/reader_document_id/README.md) covers healthy
boundary parity, failure cancellation, recovery and an open book's lifetime.

## Loading popup boundary

`app/popup.rs` composes loading messages and progress through the shared Rust
text run, rounded geometry and framebuffer surface. `App.popup_facts` reads the
current theme constants and screen dimensions without measuring or painting.
The existing FAST refresh service submits each popup/progress update, including
an empty progress rectangle. Library rebuild and thumbnail callers share this
path. Native presentation helpers still call the active theme painter
(`src/components/SimpleScreenPresentation.cpp:95-99`,
`src/components/themes/BaseTheme.cpp:221`).

Protected-open retry prepares the native restart first. Sleep cancellation
skips the popup and reset; otherwise Rust paints before native delay/reset.
Sleep arbitration and retained RTC/frontlight state remain with the sleep owner.
The old popup callbacks and no-argument restart callback remain only for injected
host fixtures; shipping dispatch and native restart-phase tests
exercise the production signatures separately.
