# Linked X3 stack audit

Build the ordinary X3 `default` firmware and compare its linked stack bounds with the integrated reference and the pinned 5caf54ee9 screen reference. The audit reads RISC-V instructions, DWARF call-frame information, linked callback tables and checked route specifications. It writes the protected-route table and all changed totals to `summary.json` under the output directory.

From the firmware checkout, with PlatformIO, Python 3.11 or later, and `patch` installed, run:

```sh
git submodule update --init --recursive
pio run -e default -j 6
export PATH="$HOME/.platformio/packages/toolchain-riscv32-esp/bin:$PATH"
python3 test/stack_routes/audit.py --elf .pio/build/default/firmware.elf --out build/stack-audit
```

The unit gate runs this command on `default`. CI runs it on `default` and,
with `--gh-release`, on the release image that it builds on Linux.
Run the [local release audit](#qualifying-the-shipped-x3-image) at release
qualification and when a device session needs that image. Use the same
release slot for both revisions and `--gh-release` on each ELF.
For example, the release dictionary
selection path reaches `operator delete` through `HtmlPages::resize` and a
page deleter. [The release proof](release_proof.py) checks both frames.

When the build workspace has moved, changed or been deleted, pass
`--source-root /path/to/checkout` to `audit.py`. The tree must be the revision
that built the ELF. The audit reads Rust files named by debug locations under
that tree’s `rust/crates/` and stops if a required file is missing. Keep the
matching SDK and generated headers in the checkout that runs the audit.

Use `--tool-prefix /path/to/riscv32-esp-elf-` for a different toolchain installation.

The X3 `default` audit at `8ffb6d1e0` counted 3,893 selected routes and 1,280
sleep continuations in `summary.json`, and 5,399 routes in
`simple-screen-stack.json`. Counts can vary with the linked image. Check
`routes` and `continuations` in the new summary for each build. Compare its
ELF hash and route deltas with the integrated reference in `data/totals.json`.
Only the qualification inputs in this directory and the firmware sources are needed.

The simple-screen comparison reads `data/simple-screen-base.json.gz` from this checkout. It contains the original route, sleep and matched-callback totals derived from the base ELF with SHA-256 `fd35edb216f6c273ff389b08f9da49eb13f72794c2e99f7e883424cafae734e4`. The runner checks the uncompressed input digest before comparing the live, linked candidate routes. Read both `simple-screen-stack.json` and the integrated `summary.json`. The latter includes stored replay continuations. Both `failures` arrays must be empty for success. Inspect `inherited_excess` for unchanged routes already above their ceiling.

For a comparison-enabled ELF, use the same entry point with its path and a new output directory. [compare_routes.py](compare_routes.py) lists the routes that this build leaves out and proves each one on the ELF. A listed route that comes back, or another route that disappears, stops the audit. The other routes stay: the keyboard keeps its direct painter, and a reader list popup skips a helper that the compiler folded into its caller. The same file names the screens that have no recorder in this build, and the audit compares that list with the image. Stored replays are qualified on the shipped image only, because the comparison build compiles several of their owners out. Its `summary.json` says so.

The audit also runs its own negative controls. `test_settings_rows.py` removes eleven linked instructions of the Settings section from every audited image. `test_screen_edges.py` removes fourteen from a comparison image. Each omission must be rejected. To repeat one of them, give it `--audit` with the output directory of an audit. Run `python3 test/stack_routes/test_screen_reference.py` to check that a changed reference allowance is rejected.

## Compare two completed audits

Audit each ELF with the tools from the revision that built it. For the
parent, use the [stored audit](../../.agents/rules/testing-debugging.md#build-size-and-stack).
Use the audit output
directories for two default audits or two comparison audits. For two
release gates give the gate output directories containing
`stack-gh-release/release/physical.tsv`.

```sh
python3 test/stack_routes/compare_audits.py BEFORE AFTER --spare 256
```

Default audits use `mode/site/task/group/occurrence/target`. The reader
counts rows in both stack audits before assigning keys. A full identity
includes the task, stable prefix, linked dispatch kind and mode (absent
for synthetic rows), and sorted target names. The stable prefix keeps
names that occur equally often in both audits, in call order. An empty
full prefix stays distinct from one with no surviving names.

1. If the counts agree, the group digest includes the target list.
2. All rows of an identity with unequal counts use a fallback group.
   Its digest uses a null marker in place of the list. A changed set
   of callbacks can then keep its partner without renumbering the
   equal-count groups.

Occurrences count from one per task and group in audit order. The
resident rows must match the stack rows in order, task, full prefix,
PC and targets. Both modes use the same pairing. Each bound still uses
the full chain. The PC and row number are only for finding the dispatch.

For a row on only one side, the report groups targets by mode under the
zero-based row number, task, PC and last three full prefix names. It
gives the largest bound and counts unexplained removals. For paired rows
it counts removed callbacks by name. Every lost key needs an explanation.

Release audits compare physical bounds by task and key. Comparison audits
use ordinary routes, screens, theme guards and sleep continuations.
The report gives the task maxima, the number of bounds that moved by
each delta and the changed keys below the reporting line on either side.
Each bound covers the whole route. Spare is ceiling minus bound in bytes.

The 256 B line controls reporting. The audit alone judges stack limits
and ceilings. A changed bound that was already below the
line is reported. A key that crosses from at least that much spare to less
fails unless `--accept-crossings FILE` gives its exact key, a tab and a
reason on one line. The report prints each accepted crossing and reason.
A changed ceiling always fails. A missing key fails unless
`--removed-functions FILE` lists a removed function in that key, one
name per line matching a complete slash-separated component. An opaque
key with no function name still needs investigation. Both lists allow
blank lines and comments starting with `#`.

## Qualifying the shipped X3 image

For current `gh_release` images, add the explicit profile flag. Changing
the ELF path alone still selects the default linked shapes. Run in a
checkout matching the image, with the map beside the ELF, the generated
`lib/I18n/I18nKeys.h` from the X3 build and a fresh output directory.

```sh
pio run -e gh_release -j 6
python3 test/stack_routes/audit.py --gh-release --elf .pio/build/gh_release/firmware.elf --out build/stack-gh-release
```

The [gate](../../scripts/gate.md#full-candidate-run) calls this audit in
`release_stack`. The separate `paired_release.py` command projects default
witnesses onto another ELF for diagnosis. The gate measures each image
independently. It checks the surviving calls and frames where LTO folded
helpers or the release log level removed debug logging.
For OPDS progress, `release_proof.py` pins the source that sets and handles
`DOWNLOADING`, the linked action table and the tap callback. If these
change, review the permitted actions before updating the pins. The normal
input walk still considers Retry. Run the negative controls with
`python3 -m unittest discover -s test/stack_routes -p 'test_release_proof.py'`.

For the two splash replay ceilings, `summary.json` records the pinned and
actual winners and the bounds for each condition under `splash_conditions`.
The release check measures both the card font open and Indic shaping under
each task prefix. Either can win within the same ceiling. A missing condition
or any other winner fails, including a tie with an unqualified path. The
default audit still requires the pinned condition to reach the maximum.

Read the ordinary reports above and `release/coverage.json` for the task
minima, selected edge counts and ratchet findings. In `release/physical.tsv`,
`bound` and `ceiling` use the named check's scope. `used` includes the task
prefix, `left` measures bytes to the stack end and `spare` subtracts the
required reserve (loop 2,048 B, render 1,536 B). `release/download.json`
records the cancellation branch including tap feedback. The unbound
PCs in `release/indirect.tsv` have no replay source binding in this
inventory. It includes register jumps beyond the selected paths.

Treat a nonzero exit as a finding or an incomplete qualification.
The physical table can still be written when a named ceiling or replay
condition fails. No default audit output is required for this command.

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

The recorded route ceilings are 8,192 B for loop and 6,656 B for render. A
growing route must leave 800 B under its ceiling. A recorded route that
reaches a stored replay is checked in two parts: its recorded part against
these values, and the joined total against the [ordinary limits](#replay-ceilings)
of both conditions. On the 16,384 B and 10,240 B
task stacks the required physical reserves are 2,048 B and 1,536 B.
Rulings 204–206 pin inherited costs in `report.py`, `budgets.py`,
`data/sleep-reserves.json` and `screen_stack.py`. The keyboard may use only
the space left up to 6,656 B. The two labels for the same regular BMP fatal log
may never exceed 8,384 B. No other loop route gets that exception. A failure
returns a nonzero status. Check both reports even when the first one fails.

Run `python3 test/stack_routes/test_routes.py` for the small regression tests.
The default host suite runs them through `stack_routes`. They cover
a folded tail behind a shared body, a deliberately oversized frame, a removed
edge, an unknown indirect target and the reserve boundaries. The full ELF
audit stays on demand.

## Maintaining the inputs

- The two compressed inputs in `data/` preserve the original route identities and callback attestations. Their uncompressed SHA-256 values are `2e80d63347eeb9d8f34e543ab460563cd57ded96ed50540db7e9eb18e7df77a8` for routes and `ce3cb32b1e9a0f49bcaf842fddf025f19f4ca9977b6cc78f73da656d53a37342` for attestations. The runner verifies both, generates the current routes from the ELF, and compares them with the replay of `x3-default.patch` and `x3-default-attestations.patch`.
- `data/sync-bindings.json` names the callback callers and targets. `bindings.py` checks the instruction or initializer that selects each one. The audit also resolves the font and bookmark prologues, dictionary leaves, download GET and progress callback, Control Center, clipping, inflater and cache cleanup. Keep the caller, call site, all legal targets, frames and before/after totals with any rebinding. A relink can change the instructions used to establish a binding.
- `x3-default-sleep-event.json` specifies the emitter and callback paths. The audit checks the linked tables and sums the emitter prefix and physical fatal continuation. The separate sleep route model follows returning and fatal paths through file I/O, image decoding and cache operations. `data/rom.json` and the two bounds files carry the qualified X3 ROM and exception limits. Requalify these when the silicon or toolchain assumptions change.
- `data/wifi.json` records the qualified physical suffix's member frames and outgoing call inventories. A difference requires a new bound. Each tracked route also has a reference total and task ceiling. A growing route with less than 800 B remaining fails the audit. Review any change to the protected family ceilings in `report.py`.

The output directory retains the disassembly, edge proofs, selected chains, sleep continuations and ELF digest for review. These are static bounds for the named routes. Measure device task watermarks separately. In the retained disassembly an address load with a zero low part reads `addi rX,rX,0 # <address> <symbol>`, as objdump prints it with `-M no-aliases`. Plain objdump prints `mv rX,rX` there and no target, so a function at an address that ends in `000` was not found by its name.

### Names that the audit pins

The route files name functions of the linked image. Some names are used
only when the audit runs on the comparison image (`simple_owners` and
`capture` in `screen_stack.py`). The unit tier does not run that audit.
A unit that renames, moves or removes a function searches this folder for
the old name before the hand-back. Search by the bare name and by its
module path with `git grep -n -F 'OLD NAME' -- test/stack_routes`.
Change each pin to the exact new name. Do not write a pattern that would
accept another function. List each pin in the hand-back with its file and
line, old and new name, and the audit that executes it (default, release
or comparison). Mark a pin that only the comparison audit executes as
not executed in the unit.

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
```

`simple-screen-stack.json` contains the linked frame sizes, indirect bindings,
tail-transfer CFI, selected task chains, unit-base totals and budget failures.
The diagnostic exercises capture, rejection, release and comparison. The
ordinary image checks bypass and the shared native text/SD observation paths.
The unit gate applies the 800 B margin to growing paths. It lists unchanged or
smaller over-ceiling paths separately under `inherited_excess`. The older
integrated gate still runs independently.

For the Rust Settings section, inspect the `settings-section/` routes in
`simple-screen-stack.json` for preparation, SD font measurement and row
rebuilds. The audit checks the theme guard separately in `settings_theme_guard`.
`settings_row_guard` is empty on this path.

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

The two calls in [PresentationSource.h](../../lib/GfxRenderer/PresentationSource.h#L135)
have these linked callers on the ordinary X3 at 087f76485.

| Caller | Task | Work while the replay frame is live |
| --- | --- | --- |
| [Popup capture](../../rust/crates/xp-ffi/src/app/scene/overlay.rs) | Loop and render | Freeze the retained parent for a transient popup |
| [Popup submission](../../rust/crates/xp-ffi/src/app/scene/overlay.rs) | Loop and render | Take the frame of a live list, or submit through the visitor of another source |
| [Shown screen](../../rust/crates/xp-ffi/src/app/scene/shown.rs) | Loop and render | Paint the first strip and feed it again to the panel |
| [Reader option](../../rust/crates/xp-ffi/src/app/epub/option_popup/rows.rs) | Render | Uses the popup submission above |
| [Gray cleanup](../../src/activities/reader/RustEpubResources.cpp#L216) | Render | Repaint the source and clean up the resident baseline |
| [Screenshot](../../src/util/ScreenshotUtil.cpp#L54) | Loop and render | Visit the source for file rows and the border |
| [Serial screenshot](../../src/main.cpp#L649) | Loop | Detach under the lock, then stream after unlocking |
| [Sleep](../../src/activities/boot_sleep/SleepRows.cpp#L12) | Loop | Freeze before exit or recapture on the entry recheck |

For a live visit, the caller, replay, visitor and any nested row painter
can all be on stack together. Detached capture returns before the later
read or release. A displayed popup can capture its parent one level
deeper. The renderer unwraps the parent for ordinary presentation access
([GfxRenderer.h](../../lib/GfxRenderer/GfxRenderer.h#L257)).

Read `replay-stack.json` to trace a total. Each `routes` entry identifies
the task, dispatch PC, prefix and deepest continuation through each
target. Append `tails[target.tail].chain` to the prefix, charge the
`frames` along that chain, drop a caller only at a `restored` edge and
include the tail's `extra` charge. The route total is the largest
alternative. `matched` retains the original screen measurement and its
inclusive total. `sites` and `bindings` record instruction evidence.
`plane_only` records the linked gray plane callback separately because
[X3 does not dispatch that slot](../../rust/crates/xp-ffi/src/display.rs#L640).
`white_only` does the same for the option paint. Only the
[white fallback](../../rust/crates/xp-ffi/src/app/epub/option_popup/white.rs)
lends it, and that module's own tables are not registered slots.

`summary.json` gives the inclusive increases in `replay_changed` and
task maxima by export in `replay`. `margin` uses the ordinary limit with all conditions.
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
The [file metrics scope](../../rust/crates/xp-ffi/src/app/scene/list.rs#L255)
starts after centring, and measurement can fail to populate the cache.
The audit retains the placement lookup, bitmap, diagnostic and allocation
alternatives. Other callers of the shared draw function keep their
original charges.

### Replay ceilings

The audit checks each stored replay, each corrected text route and each
recorded route joined to a replay twice. The maintainer approved these
ordinary limits on 23 Dec 2026 from the corrected audit of text paints:

| Condition | Loop | Render |
| --- | ---: | ---: |
| In memory: none of the three conditions below | 7,392 | 6,112 |
| All conditions | 8,512 | 7,360 |

In memory, every glyph and table is in memory. The second row adds three
conditions:

1. **Card font file access.** A paint opens a card font file or fails to open it.
2. **Indic shaping.** The text needs the shaper.
3. **A picture read from the book again.** The pixel cache and the picture file
   of a page picture are both gone, see [Page pictures](#page-pictures).

`condition` in [budgets.py](budgets.py) names the one that a route needs. The [physical reserve rule](../../.agents/rules/hardware-resources.md#linked-stack-audit)
also requires 2,048 B free on the 16,384 B loop stack and 1,536 B free
on the 10,240 B render stack, limiting physical render use to 8,704 B.

These are the deepest routes without a name on the X3 `default` image of
25 Dec 2026, after the option popup, the list header and the title of a
definition got their own painters and the image viewer got its own replay
([saved.rs](../../rust/crates/xp-ffi/src/app/epub/option_popup/saved.rs) and
[HeaderPaint.h](../../src/components/HeaderPaint.h)):

| Task and condition | Deepest route | Total | Room |
| --- | --- | ---: | ---: |
| Loop, all conditions | Popup of a book that opens, over the kept file browser list | 8,016 | 496 |
| Loop, in memory | Popup of a book that opens, over the kept file browser list | 6,944 | 448 |
| Render, all conditions | Popup of the first section build, over the kept file browser list | 7,024 | 336 |
| Render, in memory | Popup of the first section build, over the kept file browser list | 5,952 | 160 |

All four routes draw the kept list again, and with all conditions its text opens
a card font. The audit counts kept lists since 24 Dec 2026.
Before you add a frame to the text painters,
the font file open, the popup capture or the plugin toast, plan where the bytes
come from.

Some routes have a name because they were above an ordinary limit before
the two painter cuts. Until step 69 each named route had a ceiling of its
own, the measured value of the route, so that it could not grow by one
frame. The maintainer retired these ceilings on 30 Dec 2026 because all named
routes are below the in-memory limit of their task, also with all conditions.
A named route is now judged by the in-memory limit of its task
in both checks, 7,392 B on loop and 6,112 B on render. This holds also when
its deepest ending opens a card font file or shapes Indic text, where a
route without a name has the limits of the second row above. The audit
output still calls the limit of a named route `ceiling` (`replay_ceilings`
in `summary.json`, the `ceiling` column of `release/physical.tsv`).
[bound-conditions.json](data/bound-conditions.json) names the condition of
the deepest ending of each named route. The pinned condition must reach
the maximum. If several rows tie, the report lists each row, target and
condition under `replay_ties` in `summary.json` and prints the row indices
in `replay-stack.json`. A condition that only appears below the peak fails
the check.

| Task | Named routes | Names | Limit |
| --- | --- | ---: | ---: |
| Render | Section popup over boot splash, and the direct section start over boot splash | 2 | 6,112 |
| Render | Text Settings option popup, and option submission from a recorded Settings list | 2 | 6,112 |
| Render | Option popup over the catalog screen and over the KOReader settings editor | 2 | 6,112 |
| Render | Home cover loading through draw, progress or restore | 5 | 6,112 |
| Loop | Wi-Fi poll toast over Menu, Update, Transfer, Catalog, KOReader settings, Hub, OPDS, manual sync and plugin catalog | 9 | 7,392 |
| Loop | Editor return over Hub, OPDS and plugin catalog | 3 | 7,392 |
| Loop | Transfer return or exit through failure, restart or join toast | 39 | 7,392 |
| Loop | Manual sync joined | 5 | 7,392 |
| Loop | Joined total of `d1-transfer-nonselection-noop` | 1 | 7,728 |

The names are in [budgets.py](budgets.py) and [replay_paths.py](replay_paths.py).
A joined replay path matches the full ordered task prefix and stored target,
as approved on 23 Dec 2026. A plain name on loop identifies Wi-Fi poll.

The plugin drain returns to `plugin::drain::drain_all` before it draws a toast,
so its parser, delivery and exchange frames are gone by then
([drain.rs](../../rust/crates/xp-ffi/src/plugin/drain.rs#L108)). All toasts
before sleep, on entry to manual sync, and over the Wi-Fi picker and
Recorded List are within the ordinary limits and have no name. What makes
the named toasts deeper is the caller above the drain: 624 B of
Wi-Fi poll, or a Transfer or sync result delivered through the activity stack.

The Transfer toast and the 39 return or exit paths give 40 Transfer names.
The inherited labels `d1-transfer-nonselection-noop` and
`d1-transfer-child-exit` share only their exact Transfer continuations.
Their original prefixes still pass the recorded route gate. Only routes
present in the image appear in the report.

A recorded route can also join another replay than the one with its label. That
joined total has the ordinary limits. Only `d1-transfer-nonselection-noop` has a
ceiling for it, because it also reaches the manual sync toast (`child-joined`).
That ceiling is `COMBINED` in [budgets.py](budgets.py). The keyboard routes and
the BMP log keep their own limits of 6,656 B and 8,384 B.

The larger render stack accommodates
the file-backed glyph lookup during splash recording. The section popup
through `book_initial_section` and the direct `ReaderSection::begin` capture
have separate names, so the report gives the total of each. The direct
capture appears as `render/xp_splash_replay/section-start`. Since step 69
both are judged by the same limit, so the audit no longer stops growth of
the shorter path below that limit.

`section-open-render-prefix` and `native-textsettings-reject` report the
initial section and Text Settings routes respectively. Only their replay
continuations share those names. Other callers of the same exports keep the
ordinary rule. Inspect `replay_ceilings` in `summary.json` for the
named routes in use.

### Open routes

[data/open-routes.json](data/open-routes.json) lists the stored replay routes
that are above their ordinary limit with all conditions and wait for a decision
by the maintainer. Today the list is empty, so any route above a limit fails the
audit as unexpected.
The list is not a ceiling. While one of these routes remains, the audit fails
with exit status 1 and prints one `OPEN:` line. Any other failure prints an
`UNEXPECTED` line for each problem and exits 2. This covers a new route or
export above a limit, any failure in memory, a listed route that grows by one
byte, and every named route above its limit. A Python error also exits 1, but
without the `OPEN:` line, so read the last lines of the report and not only
the status.

A route is the task and its ordered caller chain, stored as a digest, because
the program counter moves with each build. `end` names the last caller. After an
improvement the report asks for a new list. Write it with
`python3 test/stack_routes/open_routes.py "$OUT" --write`, never by hand, and
review the difference. [test_open_routes.py](test_open_routes.py) pins the
contents and each kind of failure.

### XTC chapter picker

The historical route list has no chain for this screen.
[xtc_chapters.py](xtc_chapters.py) starts at the Rust `enter`, `input`,
`render` and exit calls, follows every task prefix to them, and joins the
label and refresh callbacks. `refresh` is the panel upload
that reads the prepared list again. A missing symbol, call or source line
stops the audit. `xtc-chapters.json` holds each chain and its `frames`.
The report prints `xtc-chapters/` rows. These routes stay on the limits from
before the correction, 7,392 B on loop and 5,856 B on render.

Rust owns the displayed receipt, and `xp_xtc_chapters_replay` is a named
policy slot. The replay table measures it behind every live caller. The list
is drawn by the Rust list frame, so [list_frame.py](list_frame.py) follows its
rows, its popups and its copy for sleep. `xtc_chapters.py` adds only the
labels and the refresh.

These values and limits are from before the correction of the text paints. The
first column is the native source at `e29949b24`. The replay row now has the
ordinary limits for stored replays; see the report for its current value.

| Task and route | Native | Rust | Limit |
| --- | ---: | ---: | ---: |
| Loop, enter | 6,000 | 6,000 | 7,392 |
| Loop, input | 5,904 | 5,904 | 7,392 |
| Loop, exit | 2,048 | 784 | 7,392 |
| Loop, replay under the pre-sleep toast | 7,184 | 7,312 | 7,392 |
| Render, prepare | 4,752 | 4,672 | 5,856 |
| Render, refresh | 2,288 | 2,368 | 5,856 |

The XTC page itself is measured with the action labels, see below.

### Confirmation, interval and percent dialogs

One Rust record serves the three dialogs, and `xp_dialog_replay` is its named
policy slot. The Rust list frame draws them ([list_frame.py](list_frame.py)).
An interval copies the suspended settings list first, and a percent dialog
copies the EPUB page first. The dialog is then copied over that parent, as its
sleep copy `SlotCopy`. [dialog_routes.py](dialog_routes.py) gives the rows of
both parents, and the first paint, which has no policy slot:

| Row | What it measures |
| --- | --- |
| `dialog rows: parent` | The first paint of an interval or percent dialog, which also copies the parent |

They use the two ordinary limits for stored replays. No dialog has a named
bound.

### A list that is kept while the next screen opens

`OwnedPresentation::visit` is one stored replay for two kinds of owner. A
popup layer is measured with its captured parent. The other kind is a kept
screen, a Rust record with a constant table (`app/scene/kept.rs`).
[kept_routes.py](kept_routes.py) measures each of them below every caller of a
stored replay that can show one:

- The owners are named by their exported functions. `xp_home_kept_rows` is in
  `app/home/bands/navigation.rs` and `xp_reader_list_kept_rows` in
  `app/epub/children/list_navigation.rs`. The second one keeps a Files list,
  a Library list, a reader menu or chapter list, and the end of a book. Each
  list is measured alone, with its own label function.
- `xp_wifi_kept_rows`, `xp_modes_kept_rows` and `xp_delete_kept_rows` use
  `app/scene/kept_list.rs`: the Wi-Fi list, the network menu and the delete
  question. The delete question is recorded again by the Rust list frame, below
  the shared function `lend_recorded`.
- All five lend the frozen rows with `deliver` of `app/scene/kept_list.rs`.
- No C++ screen has such a table any more. A new one stops the audit.
- An owner that is missing or has no route here stops the audit.
- A rebuild returns before the visitor runs. The rows `kept list rows:`
  measure each rebuild, and `kept list rows: visitor` measures the visitor
  with the frozen rows below it.
- A kept reader list is recorded by the closure that `lend_recorded`
  (`app/scene/kept_list.rs`) calls. The compiler can join the two; the audit
  follows both forms. The closure adds the popups of the receipt after the
  rows (`scene/list/layered.rs`), and the visitor runs after it has returned.
- A kept list never has the live option popup. Rust paints its saved copy
  (`option_popup/saved.rs`). The audit stops if the live painter is left in
  the ending of such a row.

They use the two ordinary limits for stored replays. `test_kept_routes.py`
leaves out each owner, table and group in turn.

### The Rust popup layer

`scene/overlay.rs` draws every label, bar and option popup
([popup_layer.py](popup_layer.py)):

- A new popup over the shown screen asks that screen for detached rows. The
  label is recorded after that route has returned.
- A popup above a live source is drawn while the rows of that source are lent,
  so it is charged below the live route.

The rows
`popup layer rows:` measure the label text, the copy of the text and the log
line of a refusal. The report also prints the popups on the way to sleep on
lines of their own.

### The EPUB page below its action labels

Before row 18 the port gate had no slot for the EPUB page, so the audit
could not charge it. Its native replay was already as deep.
[replay_reader.py](replay_reader.py) now charges it wherever a stored
replay is called:

- The renderer stores the Rust root `xp_epub_reader_replay`. The audit
  checks each function that names it, the call of
  `xp_native_replay_publish` beside it, and the pointer to
  `xp_epub_page_replay` in the committed receipt.
- It reads the three page tables (`ONCE`, `SHARED`, `REPEATED`) and the
  two label tables from the ELF.
- It binds every stored call of `epub/render/actions.rs` to a source line.
  A stored call without a line stops the audit.
- A live visit returns before the capture starts, and the label popup
  refuses an option dialog. Neither arm is charged there.
- `epub-replaced` and `epub-before-page` remove owners that cannot run
  while the renderer names an EPUB page. `App::replace` exits the reader
  first, and the reader loads its book before the first page.

[reader-replay.sha256](reader-replay.sha256) pins these premises and
`test_replay_reader.py` changes each one. If a file changes, check the
proof before you update its digest. The dictionary pages and the image
viewer have their own modules (`replay_dictionary.py`, `viewer_replay.py`).

### The image viewer below its action labels

The viewer stores `xp_viewer_replay` with the record of its screen.
[viewer_page.py](viewer_page.py) follows it. The record names one base, and
the audit measures each base alone:

- `frame`: the delete dialog or a white page. It is a native list frame, as
  for a popup of the viewer. This arm never decodes an image.
- `image`: the picture is decoded again and lent below the action labels.
- `error`: the error page is a native list frame below the action labels.

`Screen::paint` clears an image from the record before its first popup, so a
popup in that call has no `image` arm. `viewer-replaced` removes the screens
that only run after the viewer has forgotten its record. The audit checks the
functions that name the root and its two callbacks, the row table of an
image and the constant request of the hint capture. A copied label page can
hold an image or an error page, so the label operations are charged for both.

### The reader toolbar

[toolbar_replay.py](toolbar_replay.py) measures the toolbar when its slots
are in the policy. Every panel uses the same receipt:

- `xp_toolbar_replay` rebuilds the page and never the labels above it.
- While the panel still owes the baseline of a toolbar, the receipt lends
  the rows of that pending update. The SDK gives its reference back through
  `DeferredBaseline.release`, which is a stored call of its own.
- The audit reads both row tables from the ELF, checks each function that
  names a stored address, and reads the constant request that each caller
  passes to `xp_native_toolbar_prepare`. A new caller stops the audit.
- It binds every stored call of `toolbar_bands` to a source line. A stored
  call without a line stops the audit.
- Rows are ready when a capture asks for them. Only a later sleep picture,
  which starts at `xp_toolbar_prepare`, rebuilds the strip of the page.

[toolbar-replay.sha256](toolbar-replay.sha256) pins these premises and
`test_toolbar_replay.py` changes each one.

### The image viewer

[viewer_replay.py](viewer_replay.py) measures the viewer when its slots are
in the policy. The viewer paints, opens, packs and decodes an image through
function pointers. The linked graph has no edge for such a call, so the
module binds each one to the function that the source stores there. It
follows a load into the PNG, JPEG and GIF decoders. An indirect call there
without a binding stops the audit.

- `xp_viewer_underlay_replay` counts only below `Underlay::popup`. That
  function builds the source on its own stack and is the only linked user
  of the symbol. The audit checks this on each image.
- `xp_viewer_white_replay` has no exclusion. The renderer keeps the blank
  page after the viewer has closed, so each stored call is charged with it.
- A decoder step gets only the callbacks that its own calls use. The debug line
  of each call names the inlined method (`Source::read`, `Sink::target`) or the
  trait call. A call without a line keeps the whole record. Any other method
  stops the audit.
- A load decodes to its packed page or only reads the size, so
  `Decode::write` never opens the cache file. The audit checks the two callers
  of `images::viewer` and the source text for this.

[image_files.py](image_files.py) covers one edge that the viewer and the reader
page share. `Physical::scalar` sends a clock, seek or size request with a null
path to the native file switch. The audit checks that no `scalar` call names an
operation with a path, and then charges the edge without the file open.

`test_viewer_replay.py` removes a binding, adds an unknown call, adds a new
callback, adds a `scalar` open and adds a second user of the symbol. Each one
must fail.

### The XTC page below the same labels

The XTC reader stores its own root, `xp_xtc_replay`, over the same labels.
[xtc_page.py](xtc_page.py) binds the page of `epub/xtc/resident.rs` with its
rows, its file parser, the status mask and the error page. The labels hold
one page at a time, so a route under a stored root never mixes the two.
Only the label tables, which can hold either page, are charged for both.

- The audit checks that `Session::publish` is the one writer of the root, and
  reads the table that a copied page adopts from the ELF.
- A visit opens the file and lends its rows. A copy gives its operands away,
  and opens the file at once when it has a label. The first show of the error
  page is not a stored replay.
- A stored call of the page or its parser without a known target stops the
  audit.
- No caller is excluded. The deepest prefixes, a book that opens or builds its
  first section, cannot meet a displayed XTC page. Their totals are an upper
  bound and need no exception.

The first commit of row 20 measured the native root with the same prefixes on
the X3 `default` image of `74dca9103`.

| Deepest route of the root | Native | Rust | Limit |
| --- | ---: | ---: | ---: |
| Loop, all conditions | 8,160 | 7,632 | 8,512 |
| Render, all conditions | 7,168 | 6,640 | 7,360 |
| Loop, in memory | 6,928 | 6,400 | 7,392 |
| Render, in memory | 5,936 | 5,408 | 6,112 |

[xtc-page.sha256](xtc-page.sha256) pins these premises. The page turn itself is
not a stored replay. The audit measures only what its transfer reads
(`xp_xtc_feed`), not the load of the page before it.

### Reader steps without a shared frame

A popup of the reader can replay the whole page, so the section start, the
image probe, the page load and the page paint return their frames before the
popup is drawn. A recorded route names the old parent and child only.
[split_frames.py](split_frames.py) inserts the new steps. It adds a step only
when the linked image has the call, and `rebind-proof.json` lists each edge
under `split frames`. A replaced parent must not call the child any more.

### Text paints and their diagnostics

A recorded route names one ending for each text painter. That ending was the
shaping log or an SD transfer. [text_logs.py](text_logs.py) reads every linked
call below the text painters, measurement and font calls instead. It follows
the stored callbacks of the text provider, the SD font pool and the shaper.
Each callback is bound by the source statement at the call. An unknown
callback, a changed premise or an unknown recursion stops the audit.

The deepest branch is a font file open. `HalStorage::openFontFile` opens the
file without `SDCardManager::openFileForRead`, because that function prints
its error at once. Our line for a failed open waits in the queue below a deep
paint. A log line costs 288 B when `BoundedLog.cpp` supports its
format, and the full legacy cost otherwise. That is the cost of a queued line.
[LogHeadroom.h](../../lib/Logging/LogHeadroom.h) lets the logger write to the
serial port only from a shallow call, and the audit checks that such a line
stays below 7,392 B on loop and 5,856 B on render. Sort functions keep their own frame only.

The Rust shaper ([xp-shape](../../rust/crates/xp-shape)) runs nested OpenType lookups in
a loop. The levels wait in its work buffer on the heap (`MAX_NESTING_LEVEL`), so all eight
of them are in the frames that the audit counts, and a deeper font needs no more stack.
`Walk.shaper` proves two rules for every shaper function of the linked image: none can reach
itself, and none can reach a panic. `shaper-functions.json` lists the functions
and their frames. The font file open is deeper than every lookup. The cases `indic-nested`
and `indic-deep` run two and eight levels.

A board without PSRAM maps a shaping table from the `spiffs` flash partition and
copies it there first. [flash_driver.py](flash_driver.py) bounds the ESP-IDF calls
of that copy. It reads the ESP-IDF source that the image was built from, binds
each call through a driver table by its field name and charges the deepest chip
function. The file open before the copy is deeper than the copy. The error line of
ESP-IDF for a failed allocation would be deeper still, so
[Device::map](../../rust/crates/xp-ffi/src/font_shape/device.rs) returns before
opening the file when the largest free internal block is smaller than 256 bytes.
The audit checks that guard and the native call to FlashBlobCache.

A frozen page record (`gray::prepare`) answers glyph requests from memory and
refuses a text that needs a font file. Below it the walk leaves out font
misses and companion fonts. The shaper can still open its font there, so that
branch stays. Source premises check this rule.

`HalStorage::openPageJpeg` and `openPagePicture` open the pictures of a book page
the same way.

The audit measures each route a second time without the three conditions. `replay-resident.json` and `text-paint-resident.json`
hold these totals. A recorded text ending is cut before the shaper or the font
file. The pixel cache and the picture file of a page stay in this measurement.
The report checks both measurements against the [ordinary limits](#replay-ceilings).

The replay totals use these endings. For the other recorded routes the audit
writes `text-paint-stack.json` with the recorded value, the corrected total
and the chain. The report checks each of them against the ordinary limits, or
against the named bound if the route has one. A failure here has no ceiling.

### Page pictures

A dictionary page or a lookup notice keeps the pixels of the page below. When
they are gone, the replay decodes the picture again.
[resident_decode.py](resident_decode.py) follows each linked and stored call of
that decoder and reports two chains as `picture_decode`:

| Chain | When | Measured in |
| --- | --- | --- |
| `picture_file` | The picture file is on the card | Both measurements |
| `book_file` | The picture file is gone too, so the decoder opens the book and searches it | All conditions only |

`book_file` is the third condition. It is 1,712 B deeper than `picture_file`. In
memory it would reach 7,088 B on render, above the limit of 6,112 B. It is not
new: the audit did not follow this call before.

[page_scan.py](page_scan.py) removes one call that cannot happen. A page paint
that only collects glyphs returns before the picture painter does anything, so
it is not charged with the pixel file or the decoder.

Both files check their source premises. `test_resident_decode.py` changes them
and expects a failure.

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
The reader menu, chapter, bookmark and clipping lists, the end page rows
and the percent popup share one record and one target,
`xp_reader_list_replay`. A row popup is requested from `present_list_popup`
and reads its own list, so only that route keeps the list copy. Files, the folder
picker, Library and search store the same record and target. Their option
popup reads their own list, and the popup of a Library rebuild can cover the
displayed Library. A page
render can still find the end page, but not a child list. Sleep,
screenshot and direct child routes keep every alternative because the
percent popup, Files or Library can be current. `reader_rows` names the kinds
for a caller, and `ReaderLists` in `kept_routes.py` the labels, headers and custom
leaves of each kind, so a route never mixes two kinds. One function fills this
record (`displayed.rs`, `Live::retain`). `READER_WRITERS` names each screen that
may call it, and the audit stops when the linked image shows another one. A copied Library list draws its arrows as polygons.
`polygon_sort` proves that their rows are too short for `std::sort` to recurse.
The delivery call from `xp_native_viewer_prepare` is a tail jump. The
audit removes that caller's frame only after it finds the stack pointer
restored before the jump.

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
