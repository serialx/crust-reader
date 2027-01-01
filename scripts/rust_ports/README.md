# Native Rust port gate

The initial default-X3 baseline was firmware source `5aee6afa`, after R1 and R3a.
Later units retire entries through reviewed lock diffs.
`ports.lock` holds sorted **root target** reference pairs; `dynamic.lock` holds
sorted **table field-name** entries for the six declared port tables and
Rust-filled tables, and **table slot-index** entries for other tables. Both are
generated and both reject new and stale entries. The latter includes all native data symbols with function
relocations whose targets reach Rust, not just reader-reachable tables. It also
includes every field of the explicitly declared Rust-filled tables.

Run `python3 scripts/check_rust_ports.py --ssd1677-resident` after a matching
shared default build. PlatformIO runs
an always-built, noncached alias after linking or restoring the ELF and map.
The checker validates the map against the ELF, follows its LOAD records and
verifies selected Arduino objects against the named archive members. Stale
objects from earlier builds outside the link are ignored.
The `buildprog` alias also requires it on no-link builds. Mode is an explicit
input: `enforce` fails on errors, while `report` prints errors and continues.
A direct toolchain invocation, disabled post script, or explicitly selected
report mode can bypass enforcement. Other board environments have no hook.

The default enforce hook always runs a full check. On success it saves the
report in the build directory. The standalone command prints whether it ran
in full or reused that report. Reuse requires a match on the checker, hook,
toolchain binaries and runtime archives, policy, both locks, panel selection,
source and build paths, firmware sources, preprocessed declarations, native
objects, ELF, map and linked Rust archive. A changed or damaged report is a miss.
Other profiles, comparison, report mode, JSON output, lock writers and tools
that import the checker always run the full analysis.

## Policy contracts

Every line requires a reason after `#`; patterns are full regular-expression
matches against exact mangled symbols, not demangled guesses.

| Kind | Fields after its key | Meaning |
|---|---|---|
| table | symbol-pattern struct header | Decode each pointer slot from the named native table. |
| patch | function-symbol | Key is Table.field; one static missing relocation is filled by this reviewed runtime store. |
| import | optional build feature | Key is the exact direct import. The SSD1677 geometry query requires the ssd1677-resident feature. The gate checks its presence or absence against the compiled mode. |
| callback | none | Key is the root; explain parameter direction, retention and lifetime. |
| dispatch | caller-pattern target-pattern [method-pattern] | Bind a native caller to a stored function, or only matching method slots of a named vtable. |
| rustfill | caller-pattern header | Key is Struct.field; bind native callers to this Rust-filled function slot. |
| rustslot | exact Rust export | Check a Rust-populated source slot against the compiled archive. Lock both its binding name and target. |
| physical | exact Rust targets | Bind permission to specific root/target pairs, which must also exist in ports.lock. |
| owned | exact Rust target, owner | Assign one root/target pair to the module responsible for the operation. |
| inherited/deferred | owner | Assign nonphysical pairs from that root to a plan task. |

A dispatch caller can be `root:Table.field`, resolving the compiled function in
that slot without relying on its lambda ordinal. A vtable target requires a
method pattern. Matching the whole vtable would falsely make theme snapshots
reach unrelated methods. Every caller, target and method must exist.
Patch targets are exact native function symbols;
compiler renumbering requires a reviewed rename update. Rust-filled structs must
have a caller contract for every field. Stable `Struct.field` pseudo-targets
represent Rust-private functions; Rust code is not parsed to infer the writer.

File-local data/vtable symbols include their relative object path (without the
incidental PlatformIO library hash); global/COMDAT symbols retain shared identity.
Declared port tables use their preprocessed header field names; Rust-filled
tables use their declared field names too. Retiring a middle field therefore
removes only that field, without renaming surviving entries. Field renames still
require an explicit old/new mapping at review.

Tables without a declared header mapping, including vtables, retain the word
index relative to their own symbol's start (including any ABI prefix words).
The key is the owning symbol, its object path when local, and that index, never
an address or distance to a neighboring symbol. It is stable under relocation
and internal function renames, not virtual-method insertion/removal/reordering;
review those layout changes against the old/new method relocations. The lock
records hot/cold slot status, not every export reachable from that
slot; the root/target lock catches endpoint growth along modelled root paths.
A different route to the same root/target pair, or a new caller of an existing
hot slot without a dispatch edge, can escape. Review the pointer store and its
invocation together.

Direct imports are ratcheted through the import policy even when no static Rust
reference exists. Header prototypes add callback requirements for function
pointers, callback typedefs and structs containing callback fields. Signatures
missing from these headers and opaque void pointers are reviewed manually at an
import change. The inventory rule catches a new callback helper regardless of
whether its prototype is available. It does not prove behavior changes hidden
behind an existing opaque signature. Callback output tables may be annotated
explicitly too; receiving output storage is not itself a Rust callback.

## Moving Rust code between crates

Run these commands from the repository root. The first two inspect the worktree.
The last two read Git commits, even with unrelated local edits.

```sh
python3 scripts/idiom_ratchet.py check
python3 scripts/check_rust_ports.py --contracts-only HEAD
python3 scripts/idiom_ratchet.py step HEAD^ HEAD
python3 scripts/idiom_ratchet.py step HEAD^ HEAD --json
```

Use the previous confirmed commit as the first revision of a real step.
The second revision defaults to HEAD. The base must be on its first-parent
chain. Each merge ends a segment, and HEAD ends the last one. Each segment
pays for its own additions. Use `--details` for the full tables and
`--json` for the original single result or a list under `segments` when
the range spans several segments. Strict check compares source against
HEAD and requires an exact [count lock](../idiom.lock). Run
`python3 scripts/idiom_ratchet.py update` after a move, then check again.
A staged lock cannot hide a new item from the source comparison. On a clean
checkout HEAD already includes committed edits. Use step with a trusted base
to catch increases committed together with lock or policy edits.
The source checks cannot discover missing entries in both the declarations
and locks. Keep running the linked port gate to check actual imports, routes
and slots. The archive is still libxp_ffi.a. Header discovery also
covers crust-sys, crust-platform and crust-firmware. Update explicit header
paths in policy.txt when moving tables.

`check`, `update`, `compare` and `step` match Rust tokens before macro expansion,
ignoring whitespace and comments. For each scope and counter, they set aside
unchanged items, then pair identical moves, edits in the same file and
replacements in the same crate, in that order. Each deletion counts once.
Reports show both items, token hashes and paths.

* An export includes its export attribute through the end of the item. A
  named C function also counts separately from `extern` through its body.
* A field includes the struct name and field tokens, including its type.
  A callback field counts once, even if its signature contains pointers.
* A foreign function or static includes the ABI and its declaration,
  including attributes such as `link_name`.
* An unsafe site starts at `unsafe` and extends through its block or item.
  For a type the scanner stops at the next outer item separator.
* File guards and old host exceptions follow a byte-identical deleted file
  in the same scope. A split into a new file still needs its own guard.

[Layers](layers.json) lists allowed new local dependencies, independent
forbidden edges and desired final owners. Finish targets are advisory.
The workspace includes crate fixtures such as crust-sim. The production
subtotal excludes them. Independent test harnesses outside the crates keep
the fixture reason rule. Device Clippy excludes the simulator library.
Move and allowance columns count receipts at the destination. Routes, slots
and policy imports have only workspace totals because the locks name no crate.
Release and comparison contracts are separate. A new pair fails even if the
number of pairs stays the same.

For an expected increase, add one JSON file per counter under
`scripts/rust_ports/allowances/`, for example `P1-unsafe.json`.

```json
{"unit":"P1","counter":"unsafe","amount":1,"reason":"Read one device register in the platform adapter"}
```

The production lock also splits export names by caller. Priority is native
(src, lib or the pinned SDK), ordinary Rust, only foreign Rust declarations,
only tests, then no caller found. A function address counts as a use.
The four non-native groups list their names. A name entering one costs one
`export_rust`, `export_extern`, `export_tests` or `export_none` allowance,
even if a different name leaves. The original export-site budget still applies.
Leaving a group or gaining a native caller costs no caller allowance.

The scan reads local Git objects, including the SDK revision, and worktree
files for an uncommitted comparison. It recognizes direct spellings,
simple qualified uses, the local export macros with the name first,
test-only Rust items and common native host guards. Aliases, generated
code and more complex conditional compilation can hide or add matches.
The split describes source references. Check the ELF for linked size.

For an increase in bare unsafe operations, use a counter such as
`bare_ops:xp-ffi` with the exact increase in that crate. A fall in another
crate gives no credit. Step reads the committed per-crate counts in
`scripts/idiom.lock` at each boundary. Older histories start with the first
measurement. The CI Clippy run verifies the tip against the compiler.
For a single segment you can supply both reports with `--base-clippy`
and `--clippy`.

Stage the card before preparing the lock with update. Commit it with the
unit. Strict check grants no worktree allowance. Step reads only new committed
cards between its revisions. Update and step require a reason and a positive
amount, reject changes to old cards and charge exactly the unmatched additions
per counter, even when the total falls.
Use the exact counter names in the table. An unsafe allowance covers the
associated unsafe breakdown. Export, C function and field counts are separate.
Neither an allowance nor a move permits a forbidden dependency.

A rise in production `test_lines` requires one `test_lines` allowance card
for the exact increase. Use it only for an arm of an existing test double
left behind by a typed firmware path or a helper now called only by host
tests. Put new test code in test files.

A rise in production `unsafe_blocks` requires an `unsafe_blocks` allowance
card for the exact increase. Both `unsafe` and `unsafe_shipping` must stay
level or fall. This can happen when one large block or an `unsafe fn`
becomes one block per operation.

## Updating either lock

Use matching, freshly built default-X3 objects and the linked Rust archive:

```sh
python3 scripts/check_rust_ports.py --ssd1677-resident --write-lock /tmp/ports.next \
  --write-dynamic-lock /tmp/dynamic.next --json /tmp/ports.paths.json
```

Writing candidates does not suppress errors. Review both diffs and every new
native witness path, then copy candidates to the checked-in locks and rerun.
When files are removed, clean stale `.o` files first. The directory inventory
includes unlinked objects and cannot distinguish an obsolete object from an
intended input. Stale import, callback, owner and physical declarations also
fail; retire their policy lines with the removed paths.

### X3 simple-screen comparison

The comparison build and its port gate belong to the
[batch tier](../../.agents/rules/testing-debugging.md#firmware-checks). A unit
that changes the comparison painter runs the ordinary checker and the
[feature check](../../.agents/rules/testing-debugging.md#feature-checks).
At the batch tier check both builds. Run the ordinary checker on the release
object directory. Add `--fbf-compare` for the X3
build compiled with `XP_FBF_COMPARE=1`. Each run needs its matching native
objects and Rust archive.

The buffered diagnostic compiles out some resident screen imports.
Each `release-only` line in `fbf-compare.policy` names one release import
and cites the feature guard that removes it. The checker rejects unknown
names and imports still present in the comparison archive. Only those
imports and their callback, ownership and physical contracts are removed
from the comparison. Every other release pair must still exist.

A `release-slot` line names one exact vtable and index that no longer
reaches Rust in this build. The slot must exist in the release lock and
be absent from the comparison inventory. All other release slots must
still exist.

Additional imports, dispatch edges and exact destination owners live in
`fbf-compare.policy`. Do not repeat release entries in that file.
A release root such as `Runtime.sleep_enter` can have a deferred owner for a
named exception. Every additional pair needs a separate exact contract, even
after regenerating the comparison lock.

In comparison mode, `--write-lock` emits the additional rows for
`fbf-compare.lock` and `--write-dynamic-lock` emits only the additional
slots for `fbf-compare.dynamic.lock`. The JSON report includes full native
witness paths in either mode.

Legitimate update reasons and reviewer checks:

- A plan task removed a relay: identify the source change, remove its pairs and
  obsolete bindings/owners, and check for replacement paths. Ownership changes
  alone do not authorize growth. R-RELAY, R2b and R-RUNTIME are plan tasks;
  NONREADER, R5/R6/R7, RUNTIME-SLEEP, THEME-CHROME and SET-OWN are explicit
  deferred buckets. RUNTIME-SHOT now identifies exact serial capture contracts.
  SET-OWN covers settings persistence that re-enters Rust codecs, not a physical
  exception. Changing an owner does not permit a new pair.
  THEME-CHROME provisionally retains reader-menu and error-screen drawing through
  shared native text, text measurement, headers and footers. These still re-enter
  Rust fonts; UI-SCENE CP3 owns one all-screens migration of the four theme
  classes.
- A port, function or field was renamed/reordered: map every old/new identity
  and compare behavior. Moving data or inserting an unrelated symbol must not
  change either lock. Do not normalize distinct symbols together.
- A new callback or physical operation is deliberately required: state the
  requirement, exact root/targets, writer and caller, retained context lifetime
  and why Rust cannot invoke its owner directly. Add the import/callback or
  dispatch/rustfill contract and review every new pair and hot slot.
- A compiler/SDK change alters references: preserve both object inventories,
  explain each changed path/slot and check weak runtime binding assumptions.

A new physical line cannot globally permit an endpoint. A new root/target pair
always needs a lock change; a new Rust caller of an existing root is not visible.
Never refresh a lock only to make the build green. Coarse deferred root ownership
is a retirement assignment, not evidence that every path executes off-reader.

## Remaining proof obligations

The graph sees references, including address-taking, vptr writes, infeasible
branches and duplicate weak/COMDAT bodies. Physical annotations never stop
traversal. Project objects use -fno-rtti, so which function invokes which stored pointer
remains a manual dispatch/rustfill binding. Prebuilt C++ exception RTTI fragments
do not describe the project classes. A new target slot is visible; a new
unmodelled use of an already-hot slot need not be. Runtime-created pointers,
stored std::function state and callback lifetimes remain manual R8b work.

Locally compiled SDK/Arduino objects are inspected; prebuilt archives and ROM
are not walked. Rust is only a symbol table. Weak compiler-builtins fallbacks
are omitted only when a strong native libgcc/libm/libc definition precedes Rust
in the default link. New unmatched weak fallbacks and application weak exports
remain visible. Native LTO sections and other object formats/architectures fail;
x4pro/Xtensa is not determined. No catch-all indirect-call edges enter this gate.
The linked-image audit and manual runtime review are required for final R8b.

## Native remainder

At step 57 the default X3 has 85 pairs in [ports.lock](ports.lock) and
270 slots in [dynamic.lock](dynamic.lock). `Legacy.create` has no entries.
The earlier counts below describe the migration at step 35.

| Step | Pairs | Dynamic slots | `Legacy.create` pairs |
| --- | ---: | ---: | ---: |
| 32 | 1,000 | 735 | 204 |
| 33 | 931 | 454 | 119 |
| 34 | 888 | 334 | 77 |
| 35 candidate | 829 | 326 | 0 |

At step 35 two roots and the physical leaves covered 169 of the 829 pairs.
At step 35 `Runtime.sleep_enter` had 14 pairs (now 13, `ports.lock:57-69`),
`xp_settings_shell_theme_reload` had 41 pairs (now 28, `ports.lock:339-366`), and
the 36 `physical` policy lines covered 116 pairs. Two physical pairs are already
inside the two roots, so the distinct total is `14 + 41 + 114 = 169`. The other
660 pairs are exact owned or deferred contracts outside these groups. The
subsections below list what stays native on purpose, why it stays, and what
must be true before a later unit ports it.

### Sleep power sequence (`Runtime.sleep_enter`, 13 pairs)

`Runtime.sleep_enter` is the only native part of sleep entry. Rust runs the
phases in `rust/crates/xp-ffi/src/app/driver.rs:96-121` and the upload phase in
`rust/crates/xp-ffi/src/app/exchange.rs:445-461`. The native function is
`enterDeepSleep` in `src/main.cpp:453-536`, exposed as `sleep_enter` at
`src/main.cpp:790`. Policy lines are `deferred Runtime.sleep_enter RUNTIME-SLEEP`
(`policy.txt:171`), the two exact page owners (`policy.txt:319-320`) and the
resident-source physical line (`policy.txt:199`). Targets are
`ports.lock:57-69`.

The phase order is part of the behaviour:

- Begin constructs `SleepEntry` with `HalPowerManager::Lock`
  (`src/main.cpp:446-451,455-469`), reads whether a reader is active
  (`src/main.cpp:457`), notes the trusted time (`src/main.cpp:461`), stops
  Bluetooth (`src/main.cpp:465`), begins the reader sleep page
  (`src/main.cpp:467`, implemented at
  `src/activities/reader/RustEpubResources.cpp:961-970`) and builds the
  `SleepNetwork` attempt (`src/main.cpp:468`).
- Join calls `SleepNetwork::join` (`src/main.cpp:471-472`, `src/main.cpp:358-386`),
  which drives the Rust network policy through `xp_sleep_network_join`
  (`src/main.cpp:385`). BeforeSync calls `activityManager.goToSleep`
  (`src/main.cpp:486`), ends the reader sleep page (`src/main.cpp:487`,
  `src/activities/reader/RustEpubResources.cpp:981-992`), saves or removes the
  Quick Resume frame (`src/main.cpp:489-499`) and optionally joins for sync
  (`src/main.cpp:501`, `src/main.cpp:389-402`).
- Finish tears down Wi-Fi (`src/main.cpp:516-519`), puts tilt to sleep
  (`src/main.cpp:527`), puts the display to sleep (`src/main.cpp:528`), prepares
  storage for deep sleep (`src/main.cpp:529`) and calls `startDeepSleep`
  (`src/main.cpp:533`). `std::destroy_at(&entry)` releases the power lock and
  network after wake preparation (`src/main.cpp:534`).

This sequence must keep the native order. It cannot be tested without a real
deep sleep. Before porting it, an owner would need a hardware pass on X3 and X4
in normal and inverted modes with manual and timeout sleep, USB connected and
disconnected, wake position, Quick Resume and network sync; checks that the
power lock covers the same period, BLE stops before Wi-Fi use, the reader page
reference is held across sleep and released once, and tilt, display and storage
deep-sleep calls stay in the same order; plus host tests for each phase return
value and failure path and an emulator comparison of screen, panel bytes and
stored files. None of these exists as a deterministic substitute for real deep
sleep.

### Themes (`xp_settings_shell_theme_reload`, 28 pairs)

Theme reload stays native. Rust calls `xp_settings_shell_theme_reload` on the
first exit from each Settings visit
(`rust/crates/xp-ui/src/settings/root.rs:169-174,371-381`,
`rust/crates/xp-ffi/src/app/settings.rs:269-270`) and when the theme changes
(`rust/crates/xp-ffi/src/app/settings/section/edits.rs:77-81`). The C++ entry
is `src/activities/settings/RustSettingsDrawing.cpp:30-36`, which calls
`UITheme::changeTheme` or `UITheme::reload` (`src/components/UITheme.cpp:29-40`).
`UITheme::setTheme` installs one of four concrete classes: `BaseTheme`,
`LyraTheme`, `Lyra3CoversTheme` and `RoundedRaffTheme`
(`src/components/UITheme.cpp:46-80`). Policy lines are the `THEME-CHROME`
provisional exception (`policy.txt:194-195`), the deferred R5 line
(`policy.txt:36`), the import (`policy.txt:168`), the resident-source physical
line (`policy.txt:200`) and exact owners such as
`policy.txt:268,563,874`.

Each of the four vtables reaches all 28 pairs through six hot slots, indexes
5 to 10 (`dynamic.lock:184-189,190-195,233-238,239-244`). The six methods are
`fillBatteryIcon`, `drawButtonHints`, `drawSideButtonHints`, `drawHeader`,
`drawSubHeader` and `drawPopup`
(`src/components/themes/BaseTheme.cpp:92,222,266,528,544,617`,
`src/components/themes/lyra/LyraTheme.cpp:42,74,109,46`,
`src/components/themes/roundedraff/RoundedRaffTheme.cpp:32`). These slots are
vtable references during theme installation; they do not mean every theme
change redraws every control.

A port would have to move all four theme classes and their shared text, header,
footer and popup drawing to Rust, not one screen at a time. Before removing the
28 pairs or the 24 hot slots, tests would need to cover every screen family,
theme change during render, popup progress and transition replay, text-field
cursor, battery icon, header and footer layout, built-in, SD and vector fonts,
both polarities and panel refresh kinds and counts. Hardware checks on X3 and X4
would then compare the panel output and refresh order. A reader-only port would
duplicate the composition still used by Home, Settings, keyboard and dialogs
(`policy.txt:194-195`).

### Shared nested replay (`xp_native_sleep_capture`, 3 pairs)

Update after row 18: the EPUB page is no longer one of these operations.
`rust/crates/xp-ffi/src/app/epub/render/pages.rs` owns its page registry, strip,
reopen and release tables, so sleep and the serial screenshot call typed Rust
slots (`EpubOnce`, `EpubShared` and `EpubRepeat` in `policy.txt`). The keyboard
moved before it (e1b55c465). `xp_native_sleep_capture` keeps one pair,
`xp_ui_plan_replay`. After rows 27 to 29 the
reader toolbar is in Rust too: `rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs`
publishes `xp_toolbar_replay` (slots `Toolbar*`).
The rest of this section records the state before these moves.

The sleep screen keeps three native nested replay operations:
`xp_ui_plan_replay` for lists (`rust/crates/xp-ffi/src/ui_plan.rs:820`),
`xp_epub_frozen_rows` for reader pages
(then in `rust/crates/xp-ffi/src/app/epub/render.rs`) and `xp_keyboard_image_rows`
for the keyboard (then in `rust/crates/xp-ffi/src/app/keyboard.rs`). The sleep
capture transfer is `src/activities/boot_sleep/SleepRows.cpp:7-15`. The three
pairs were in `ports.lock`; the one that is left is `ports.lock:314`. Its policy line is
`policy.txt:851`, with callback and import at `policy.txt:813,821` and
dispatch at `policy.txt:314`.

These operations are shared outside sleep: list bands replay through
`src/components/ListBandPresentation.cpp:70,72,219,221`, reader pages and
toolbar overlays through
`rust/crates/xp-ffi/src/app/epub/render/pages.rs:312,455` and
`rust/crates/xp-ffi/src/app/epub/toolbar_bands/direct.rs:545`, and
keyboard images and dialogs through
`rust/crates/xp-ffi/src/app/scene/list/sleep_copy.rs`. The
toolbar, dialogs and keyboard use them on their ordinary screens too.

Decision: documented, not ported. The SL3 estimate is three separately testable
changes touching roughly six to ten source files plus bindings and tests. Risk
is highest for list and page lifetimes and medium to high for keyboard rebuilds.
The combined gain on this gate is at most three sleep pairs. Before porting, a
change would have to preserve the parent rows below a dialog
(`rust/crates/xp-ffi/src/app/startup/replay/dialog.rs`), list plan recording,
scratch ownership and partial-band geometry across lists, settings and
confirmation dialogs; retained EPUB page and status rows and page lifetime
across toolbar and nested reader menu and percentage dialogs; and keyboard
composition over lists, deferred pixel release and rebuilding on input screens
outside sleep. Tests would need to recheck every named non-sleep consumer,
including screenshots and popup teardown, the four sleep replay probes, a fresh
linked audit and an X3 emulator comparison with heap numbers. Hardware
checks would repeat the sleep and wake matrix.

### Physical leaves (`physical`, 28 lines, 82 pairs)

Physical policy lines name display, HAL, storage and codec operations that the
native SDK still implements. The counts below are re-counted from `ports.lock`
at step 45:

| `policy.txt` lines | Physical roots retained | Pairs |
| --- | --- | ---: |
| 12-15 | `EPUB.render_physical_operation`, `App.refresh`, `CatalogWindow.window`, `XP_CATALOG_WINDOW` | 32 |
| 173, 198, 293, 309, 325, 327, 559, 875 | `EPUB.render_restore_bw`, `EPUB.display_source`, `xp_native_simple_band_prepare`, `xp_native_simple_band_release`, `xp_native_screen_replace_pending`, `xp_native_screen_seed`, `Runtime.display_poll`, `xp_native_list_frame` | 16 |
| 172 | `EPUB.render_physical_query` | 1 |
| 9-10, 18-19, 34, 551 | `EPUB.input_raw_contact`, `EPUB.local_calendar`, `WiFi.clock_sync`, `XP_WIFI_PHYSICAL`, `EPUB.status_facts`, `xp_reader_clock` | 9 |
| 20, 174, 188 | `EPUB.protection_index`, `EPUB.protection_stream`, `xp_native_page_jpeg` | 9 |
| 856-859 | `xp_native_sleep_facts`, `xp_native_sleep_gray_base`, `xp_native_sleep_normalize`, `xp_native_sleep_vcom` | 13 |
| 199-200 | `Runtime.sleep_enter` and `xp_settings_shell_theme_reload`, already counted above | 2 |
| Total | | 82 |

These are not a refactoring order. A port removes a physical line only when the
actual native operation is replaced. Before porting a group:

- Display, band, popup, restore and screenshot leaves need a real controller and
  bus implementation behind the Rust display driver. Tests must compare panel
  commands, bytes, order, refresh kinds and counts, grayscale and inverted modes
  on X3 and X4 hardware; emulator comparisons also need matching panel traces
  and heap numbers.
- HAL leaves (clock, battery, input ADC, trusted time) need the device HAL
  implemented in Rust or in a new board layer, with host tests for the current
  SDK adapters and device checks for RTC, battery, ADC and tilt readings.
- Storage and codec leaves (protected-book index and stream, miniz byte stream,
  JPEGDEC row callback) need the real byte stream or decoder replaced. Keep the
  protected-book error behavior and cache bytes, pass the protection,
  image-golden, malformed-input and allocation-failure tests, and check JPEG
  output on hardware when JPEGDEC is replaced by a Rust decoder or another HAL.
- Sleep display leaves (`policy.txt:830,839,850,857-859`) need the sleep gray base,
  normalization and VCOM refresh moved into the display HAL, followed by the
  physical sleep and wake checks on both panels, including USB VCOM and inverted
  modes.

Physical annotations do not prove execution and do not block traversal. Do not
move a physical operation behind a generic Rust callback or a new table to lower
the count.

### Later move away from Arduino and ESP-IDF

A later move to `esp-hal` (not planned now) would replace the display, HAL,
storage, radio and codec leaves anyway. Porting them into a new Rust layer
before that would duplicate work. Such a move would need new board HAL traits
and drivers, builds for every board profile, and physical hardware checks for
panel, SD, RTC, battery, radio and USB before any policy line is removed.
