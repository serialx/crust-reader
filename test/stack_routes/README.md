# Linked X3 stack audit

Build the ordinary X3 `default` firmware and compare its linked stack bounds with the integrated reference and the pinned 5caf54ee9 screen reference. Both the release and the diagnostic automatically select the corresponding simple-screen checks. The audit reads RISC-V instructions, DWARF call-frame information, linked callback tables and checked route specifications. It writes the protected-route table and all changed totals to `summary.json` under the output directory.

From the firmware checkout, with PlatformIO, Python 3.11 or later, and `patch` installed, run:

```sh
git submodule update --init --recursive
pio run -e default -j 6
export PATH="$HOME/.platformio/packages/toolchain-riscv32-esp/bin:$PATH"
python3 test/stack_routes/audit.py --elf .pio/build/default/firmware.elf --out build/stack-audit
```

Use the same command with `--elf .pio/build/gh_release/firmware.elf` and a different output directory for the release build. Use `--tool-prefix /path/to/riscv32-esp-elf-` for a different toolchain installation.

The X3 `default` audit at `8ffb6d1e0` counted 3,893 selected routes and 1,280
sleep continuations in `summary.json`, and 5,399 routes in
`simple-screen-stack.json`. Counts can vary with the linked image. Check
`routes` and `continuations` in the new summary for each build. Compare its
ELF hash and route deltas with the integrated reference in `data/totals.json`.
Only the qualification inputs in this directory and the firmware sources are needed.

The simple-screen comparison reads `data/simple-screen-base.json.gz` from this checkout. It contains the original route, sleep and matched-callback totals derived from the base ELF with SHA-256 `fd35edb216f6c273ff389b08f9da49eb13f72794c2e99f7e883424cafae734e4`. The runner checks the uncompressed input digest before comparing the live, linked candidate routes. Read both `simple-screen-stack.json` and the integrated `summary.json`. The latter includes stored replay continuations. Both `failures` arrays must be empty for success. Inspect `inherited_excess` for unchanged routes already above their ceiling.

For a comparison-enabled ELF, use the same entry point with its path and a new output directory. Run `python3 test/stack_routes/test_screen_edges.py --audit build/compare-stack-audit` on that output to check eleven deliberate omissions. Run `python3 test/stack_routes/test_screen_reference.py` to check that a changed reference allowance is rejected.

## How the audit counts stack

Each route starts at a task entry or a named callback. The audit looks up the linked
address and stack frame of each function. It follows calls and jumps by address.
When names share a single address, either name can identify the same code. The
audit keeps the largest frame for repeated names. For an inlined function it
checks the call to the surviving successor. It counts the caller and shared
`OUTLINED_FUNCTION_*` bodies even on tail jumps. The sleep and screen analyses
only remove a caller frame where they separately prove stack restoration.

`current.py` maps the historical labels to the current firmware. Inspect
`rebind-proof.json` for retired branches and release-only changes. For example,
Activity.cpp:10–12 becomes a return with release logging. The clipping path
builder at clippings/mod.rs:52 only joins bytes. The old file-write cost remains
as separate padding on those routes. The selected chain's `allowance` counts
the extra frames at the end. Actual persistence follows transaction.rs:152–180
and codec.rs:41 to the write callback.

`data/linked-helpers.json` lists allowed intermediate functions for specific
pairs. `data/callback-helpers.json` does the same for the path to a callback.
Every intermediate hop needs a linked instruction. The audit chooses the
largest linked alternative. For indirect calls it also requires the source
binding, an indirect instruction and a listed target in `data/dispatch.json`.
The source line there identifies the dispatch or an inlined caller on
7ced73045. The individual route evidence and target names disambiguate
callers with several slots. Verify the source and initializer before changing
a target. See `selected-edge-audit.json` for the instructions and
`selected-production-chains.json` for the charges. The two Wi-Fi prefixes use
the same checks and are saved in `wifi-prefixes.json`. The physical checker
reads the local switch tables for json.rs:21 and the settings writer and
requires every case address to stay inside its function.

The ordinary route ceilings are 8,192 B for loop and 6,656 B for render. A
growing route must leave 800 B under its ceiling. On the 16,384 B and 10,240 B
task stacks the required physical reserves are 2,048 B and 1,536 B.
Rulings 204–206 pin inherited costs in `report.py`, `budgets.py`,
`data/sleep-reserves.json` and `screen_stack.py`. The keyboard may use only
the space left up to 6,656 B. The two labels for the same regular BMP fatal log
may never exceed 8,384 B. No other loop route gets that exception. A failure
returns a nonzero status. Check both reports even when the first one fails.

Run `python3 test/stack_routes/test_routes.py` for the small regression tests,
also registered as `stack_route_guards` in the default host suite. They cover
a folded tail behind a shared body, a deliberately oversized frame, a removed
edge, an unknown indirect target and the reserve boundaries. The full ELF
audit stays on demand.

## Maintaining the inputs

- The two compressed inputs in `data/` preserve the original route identities and callback attestations. Their uncompressed SHA-256 values are `2e80d63347eeb9d8f34e543ab460563cd57ded96ed50540db7e9eb18e7df77a8` for routes and `ce3cb32b1e9a0f49bcaf842fddf025f19f4ca9977b6cc78f73da656d53a37342` for attestations. The runner verifies both, generates the current routes from the ELF, and compares them with the replay of `x3-default.patch` and `x3-default-attestations.patch`.
- `data/sync-bindings.json` names the callback callers and targets. `bindings.py` checks the instruction or initializer that selects each one. The audit also resolves the font and bookmark prologues, dictionary leaves, download GET and progress callback, Control Center, clipping, inflater and cache cleanup. Keep the caller, call site, all legal targets, frames and before/after totals with any rebinding. A relink can change the instructions used to establish a binding.
- `x3-default-sleep-event.json` specifies the emitter and callback paths. The audit checks the linked tables and sums the emitter prefix and physical fatal continuation. The separate sleep route model follows returning and fatal paths through file I/O, image decoding and cache operations. `data/rom.json` and the two bounds files carry the qualified X3 ROM and exception limits. Requalify these when the silicon or toolchain assumptions change.
- `data/wifi.json` records the qualified physical suffix's member frames and outgoing call inventories. A difference requires a new bound. Each tracked route also has a reference total and task ceiling. A growing route with less than 800 B remaining fails the audit. Review any change to the protected family ceilings in `report.py`.

The output directory retains the disassembly, edge proofs, selected chains, sleep continuations and ELF digest for review. These are static bounds for the named routes. Measure device task watermarks separately.

## FBF-3 simple screens

To independently regenerate and verify the checked-in base totals, use the matched 5caf54ee9 ordinary X3 ELF (SHA-256
`fd35edb216f6c273ff389b08f9da49eb13f72794c2e99f7e883424cafae734e4`),
an ordinary candidate ELF, and its linked XP_FBF_COMPARE diagnostic ELF.
Give each image a separate output directory. With the toolchain on PATH:

```sh
python3 test/stack_routes/audit.py --elf "$BASE_ELF" --out "$OUT/base"
python3 test/stack_routes/audit.py --elf "$RELEASE_ELF" --out "$OUT/release" \
  --unit-base-audit "$OUT/base" --screen-mode release
python3 test/stack_routes/audit.py --elf "$COMPARE_ELF" --out "$OUT/compare" \
  --unit-base-audit "$OUT/base" --screen-mode compare
python3 test/stack_routes/test_screen_edges.py --audit "$OUT/compare" --base-audit "$OUT/base"
```

`simple-screen-stack.json` contains the linked frame sizes, indirect bindings,
tail-transfer CFI, selected task chains, unit-base totals and budget failures.
The diagnostic exercises capture, rejection, release and comparison. The
ordinary image checks bypass and the shared native text/SD observation paths.
The negative check removes one real instruction or target at a time from a copy
of the diagnostic disassembly and checks that the audit rejects each omission.
The unit gate applies the 800 B margin to growing paths. It lists unchanged or
smaller over-ceiling paths separately under `inherited_excess`. The older
integrated gate still runs independently.

For the Rust Settings section, inspect the `settings-section/` routes in
`simple-screen-stack.json` for preparation, SD font measurement and row
rebuilds. The audit checks the theme guard separately in `settings_theme_guard`.
`settings_row_guard` is empty on this path. The omission test in
`test_settings_rows.py` requires a historical ELF with the native row guard.

Run `python3 -m unittest discover -s test/stack_routes -p 'test_*.py'` for
the host tests, including the Settings height callback checks in
`test_settings_height.py` and the synthetic native dispatch checks in
`test_settings_delivery.py`.

## Stored replay and paint

The same audit command runs [replay.py](replay.py) on the candidate. Each
`rustslot` in the [port policy](../../scripts/rust_ports/policy.txt) must
resolve to a linked frame. The audit groups exports by operation and uses
the inlined function at each indirect call or register tail to identify
its operation. Adding another owner of an existing operation extends the
target set. An unknown operation, missing symbol, empty target set or
unbound replay caller stops qualification. A new kind of dispatch or
visitor needs its own source and instruction evidence.

The two calls in [PresentationSource.h](../../lib/GfxRenderer/PresentationSource.h#L125)
have these linked callers on the ordinary X3 at 087f76485.

| Caller | Task | Work while the replay frame is live |
| --- | --- | --- |
| [Popup capture](../../src/components/PopupPresentation.cpp#L84) | Loop and render | Freeze the retained parent for a transient popup |
| [Popup submission](../../src/components/themes/BaseTheme.cpp#L624) | Loop and render | Submit through the live list visitor |
| [Popup restore](../../src/components/PopupPresentation.cpp#L238) | Loop and render | Paint the first strip and feed the resident upload |
| [Reader option](../../src/activities/reader/RustEpubResources.cpp#L1414) | Render | Submit through the live list visitor |
| [Gray cleanup](../../src/activities/reader/RustEpubResources.cpp#L200) | Render | Repaint the source and clean up the resident baseline |
| [Screenshot](../../src/util/ScreenshotUtil.cpp#L54) | Loop and render | Visit the source for file rows and feedback |
| [Serial screenshot](../../src/main.cpp#L668) | Loop | Detach under the lock, then stream after unlocking |
| [Sleep](../../src/activities/boot_sleep/SleepRows.cpp#L12) | Loop | Freeze before exit or recapture on the entry recheck |

For a live visit, the caller, replay, visitor and any nested row painter
can all be on stack together. Detached capture returns before the later
read or release. A displayed popup can capture its parent one level
deeper. The renderer unwraps the parent for ordinary presentation access
([GfxRenderer.h](../../lib/GfxRenderer/GfxRenderer.h#L262)).

Read `replay-stack.json` to trace a total. Each `routes` entry identifies
the task, dispatch PC, prefix and deepest continuation through each
target. Append `tails[target.tail].chain` to the prefix, charge the
`frames` along that chain, drop a caller only at a `restored` edge and
include the tail's `extra` charge. The route total is the largest
alternative. `matched` retains the original screen measurement and its
inclusive total. `sites` and `bindings` record instruction evidence.
`plane_only` records the linked gray plane callback separately because
[X3 does not dispatch that slot](../../rust/crates/xp-ffi/src/display.rs#L640).

`summary.json` gives the inclusive increases in `replay_changed` and
task maxima by export in `replay`. `margin` uses the ordinary task ceiling.
`physical_free` uses the actual task size. `margin_8192` and `above_7092`
are historical comparisons. The static bounds include shared screen
suffixes. A retained prefix and the deepest font,
filesystem and SPI calls may never coincide in one execution. This audit
does not measure a device watermark or cover every native source, private
page painter, nested popup state, SDK continuation or panic path.

### Splash text recording

Only the edge from the [splash recorder](../../rust/crates/xp-ffi/src/app/startup/splash.rs#L78)
to [text drawing](../../rust/crates/xp-ffi/src/app/text_paint.rs#L110)
gets the zero-line bound. The [boot view](../../rust/crates/xp-ui/src/boot/view.rs#L118)
centres each label by measuring its width and leaves the line count at
zero. Both live and detached replay build a fresh portrait scene. A
saved popup paints its messages separately. The [manifest](splash-text.sha256)
pins the command construction, forwarding and paint code. Review the
whole path before updating it. Source drift or a changed recorder
initializer restores the wrapped terminal alongside the paint paths.
Missing linked evidence stops qualification.

Inspect `splash_text` in `replay-stack.json` for the alternatives from
`draw` inclusive and any reason the narrowing was disabled. The
[plan walk](../../rust/crates/xp-ffi/src/textm.rs#L784) can ask
[DrawingFace](../../rust/crates/xp-core/src/textm/native.rs#L699)
for a nonresident glyph. A cold SD face can open during this lookup.
The [file metrics scope](../../rust/crates/xp-ffi/src/app/scene/list.rs#L258)
starts after centring, and measurement can fail to populate the cache.
The audit retains the placement lookup, bitmap, diagnostic and allocation
alternatives. Other callers of the shared draw function keep their
original charges.

### Replay ceilings

Each new replay path normally leaves 800 B below the task ceiling, so
the ordinary limits are 7,392 B on loop and 5,856 B on render. The
[physical reserve rule](../../.agents/rules/hardware-resources.md#L105)
also requires 2,048 B free on the 16,384 B loop stack and 1,536 B free
on the 10,240 B render stack, limiting physical use to 8,704 B.
The last column below is physical stack minus the named ceiling. All values are bytes.

| Task and route | Release 3 | Ceiling | Physical margin |
| --- | ---: | ---: | ---: |
| Loop, pre-sleep toast over QR | 7,776 | 8,064 | 8,320 |
| Loop, pre-sleep toast over Text Settings | 7,712 | 8,032 | 8,352 |
| Loop, pre-sleep toast over Crash | 7,680 | 7,808 | 8,576 |
| Render, section popup over boot splash | 7,344 | 7,264 | 2,976 |
| Render, direct section start over boot splash | — | 6,000 | 4,240 |
| Render, Text Settings option popup | 6,064 | 6,352 | 3,888 |
| Loop, Wi-Fi poll toast over Menu | — | 9,024 | 7,360 |
| Loop, Wi-Fi poll toast over Recorded List | — | 8,752 | 7,632 |
| Loop, Wi-Fi poll toast over Update | — | 8,864 | 7,520 |
| Loop, pre-sleep toast over Keyboard (prepare and replay) | — | 8,032 | 8,352 |
| Loop, pre-sleep toast over Menu | — | 8,032 | 8,352 |
| Loop, pre-sleep toast over Recorded List | — | 7,760 | 8,624 |
| Loop, pre-sleep toast over Update | — | 7,872 | 8,512 |
| Render, Text Settings option submission from a recorded Settings list | — | 5,984 | 4,256 |
| Loop, Wi-Fi poll toast over Wi-Fi picker | — | 8,816 | 7,568 |
| Loop, Wi-Fi poll toast over Transfer | — | 8,928 | 7,456 |
| Loop, Wi-Fi poll toast over Catalog or KOReader settings | — | 8,992 | 7,392 |
| Loop, Wi-Fi poll toast over Hub or OPDS | — | 9,104 | 7,280 |
| Loop, Wi-Fi poll toast over manual sync | — | 9,040 | 7,344 |
| Loop, Wi-Fi poll toast over plugin catalog | — | 9,120 | 7,264 |
| Loop, pre-sleep toast over Wi-Fi picker | — | 7,824 | 8,560 |
| Loop, pre-sleep toast over Transfer | — | 7,936 | 8,448 |
| Loop, pre-sleep toast over Catalog or KOReader settings | — | 8,000 | 8,384 |
| Loop, pre-sleep toast over Hub or OPDS | — | 8,112 | 8,272 |
| Loop, pre-sleep toast over manual sync or Details | — | 8,048 | 8,336 |
| Loop, pre-sleep toast over plugin catalog | — | 8,128 | 8,256 |
| Loop, pre-sleep toast over Home | — | 7,776 | 8,608 |
| Loop, Editor return over Hub or OPDS | — | 7,424 | 8,960 |
| Loop, Editor return over plugin catalog | — | 7,440 | 8,944 |
| Render, option popup over catalog screen | — | 6,272 | 3,968 |
| Render, option popup over KOReader settings editor | — | 6,256 | 3,984 |

All ceilings are permanent no-growth exceptions in [budgets.py](budgets.py).
The joined replay paths approved on 23 Dec 2026 match the full ordered
task prefix and stored target. For targets shared by the two toasts,
the plain name identifies Wi-Fi poll and the shorter route uses the suffix
`/pre-sleep`. Both keyboard labels identify the same stack.

The table below summarizes the other approved groups. Each entry in
[replay_paths.py](replay_paths.py) has its own ceiling in bytes. The
largest value in a row applies only to the path that measured it.

| Task and group | Paths | Ceiling range | Least physical margin |
| --- | ---: | ---: | ---: |
| Loop, Transfer return or exit through failure, restart or join toast | 44 | 7,408–8,784 | 7,600 |
| Loop, manual sync enter or joined | 8 | 8,400–8,768 | 7,616 |
| Render, Home cover loading through draw, progress or restore | 7 | 6,176–6,672 | 3,568 |

The two Transfer toasts in the first table and the 44 return or exit paths
give 46 separate Transfer ceilings. The inherited labels
`d1-transfer-nonselection-noop` (8,704 B) and `d1-transfer-child-exit`
(7,408 B) share only their exact Transfer continuations. Their original
prefixes still pass the ordinary gate. Only routes present in the image
appear in the report.

The larger render stack accommodates
the file-backed glyph lookup during splash recording. The section popup
through `book_initial_section` and the direct `ReaderSection::start`
capture have separate bounds so the longer path cannot hide growth in
the shorter one. The latter appears as `render/xp_splash_replay/section-start`.

`section-open-render-prefix` and `native-textsettings-reject` report the
initial section and Text Settings routes respectively. Only their replay
continuations share those ceilings. Other callers of the same exports keep the
ordinary rule. Inspect `replay_ceilings` in `summary.json` for the
named exceptions in use.

### Which source can still be live?

The normal audit also writes `replay-unfiltered.json` for the cross
product before owner checks. In `replay-stack.json`, `excluded` lists
the task, PC, prefix and reason for each removed replay owner. Look up
the reason in [replay_owners.py](replay_owners.py). The audit removes the
whole alternative before computing nested callback maxima and matched
totals. New exports remain charged. The direct Text Settings option
submission is included even when the selected historical routes miss it.

A push can preserve the previous picture. QR, Text Settings, Crash and
Message have specific exit and input rules. The reader cannot still be
showing one of those receipts when it builds the first section. Splash
can survive entry. A plugin toast during sleep preparation runs before
exit and can cover QR, Text Settings or Crash. The SD error message
precedes subscription loading. See the source lines beside each rule.
The [source manifest](replay-owners.sha256) pins those premises, including
the absence of additional transitions. If a file changes, check the
affected proof and update its digest only if it still holds. On a mismatch the source test fails and the audit
charges the full cross product, recording `exclusions_disabled`. Run the audit from the checkout that built the ELF.

For a historical comparison, first run the **release 3 checkout's own**
`test/stack_routes/audit.py` on its X3 default ELF, with its generated
I18n headers available. Then run this checkout's comparison on that output.

```sh
python3 -B test/stack_routes/replay.py --native-release3 "$RELEASE_AUDIT"
```

Compare `$RELEASE_AUDIT/replay-native.json` with the current
`replay-unfiltered.json` by task, caller, mode and screen. The old
`PresentationSource` stored an ordinary function pointer. `native_refs`
records its address in each of the five receipt initializers. Neither
comparison file changes a ceiling or substitutes for the normal gate.
