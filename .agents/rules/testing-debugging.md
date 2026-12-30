# Verification

There is no human code review. These checks are the gate. Run them on the
final commit for each tier. See [Host tests of a unit](#host-tests-of-a-unit)
for the host checks. Report a check that could not run as not run, with the reason.

## Testing and verification workflow

| Change | Checks |
| --- | --- |
| Documents only | Inspect the diff, resolve links and anchors, check examples against the source, run the tests that read the changed files (`node --test test/firmware_comment.test.js` reads `README.md`) |
| Host-only scripts, tests or diagnostics | The above, the affected host tests, and the changed commands including a failure case |
| Anything that can affect the firmware or its build | Both tiers of [firmware checks](#firmware-checks) before merge to `develop` |

## Firmware checks

For unit output comparisons use [reference recordings](../../docs/decisions/04-recordings.md)
for all proven rows of each screen family the unit touches.
Keep parent pairs for bisection.

A recording or a host row is evidence for output only. It covers panel
bytes and their order, refresh kinds and counts, card files and network
bytes. It gives no evidence for heap, stack, image size, static RAM, speed
or binary identity. Compare image size, static RAM and stack with the
parent's build. Compare heap and speed with a parent pair. Reproduce a
failure on the parent before you call it inherited.

<a id="rows-proven-on-the-mac"></a>
**Rows proven on the Mac.** A row is one case that a
[host runner](../../rust/crates/crust-sim/README.md) replays on the Mac
against a recording of what the chip image sent. A row is proven when the
batch tier of the last confirmed step ran it and every part that the runner
compares matched. A row that differs at a step is not proven until its
cause is found.

A unit runs all proven rows of each screen family it touches. The task
card names each family, its rows, the recording set with the SHA-256 of
its list of checksums, and the command. Report the number of rows and the
last line of the runner.

On the emulator the unit runs only its [own cases](#case-selection):

1. Every case that must show a wanted change of output. List each differing state.
2. One X3 parent pair for each affected screen, with the entry, a warm
   repeat and the return, as [Heap](#heap) says.
3. The [displayed source checks](#displayed-source) for a drawing change on a C3 board.

The stack audit, the port gate, image size and static RAM do not change.
Include every family that uses a changed shared file. Run a row that differs once more. If it differs again, reproduce
it with an X3 parent pair before you attribute it. A join and the batch
tier do not change: the batch tier runs the step cases on the emulator with
paired heap.

| Tier | Who and when | Checks |
| --- | --- | --- |
| Unit | The worker on every unit, against the task parent | Formatting, Rust tests, the [host tests of the unit](#host-tests-of-a-unit), the `default` build with image size and static RAM, the [port gate](../../scripts/rust_ports/README.md), the stack audit with no ceiling raised, the [unit's own X3 cases](#case-selection) with paired heap on each. For a change specific to one board family, also build one profile of that family. A unit that changes Rust sources also runs the [feature checks](#feature-checks) of every board. Run all [rows proven on the Mac](#rows-proven-on-the-mac) for each family the unit touches. |
| Join | The worker that puts several finished units on one branch | Builds, formatting, Rust tests, the whole default host lane, the stack audit, the port gate, the strict ratchet check on the join tip (`python3 scripts/idiom_ratchet.py check`), the [ratchet step check](../../scripts/rust_ports/README.md#moving-rust-code-between-crates) from the previous confirmed step (`python3 scripts/idiom_ratchet.py step BASE HEAD`), which judges each first-parent merge as its own segment, and an emulator comparison only of the screen groups that two or more of its units touch, plus anything a conflict resolution changed |
| Batch | The coordinator's preparation and integration workers once per integration step, on the stacked commits | All unit checks plus [full static analysis](#code-quality), every board profile in the CI matrix, device_control, the [comparison image](#comparison-image) with its port gate and its stack audit, and [step cases](#case-selection) with paired heap. Run `python3 scripts/check_cached_build.py` once per step. Qualify the full set before release or RC. Run the [mutation lane](#code-quality) when a unit of the step changes an owner that it tests or a sensitivity harness, and once before a release or RC. |

A join does not repeat the cases each unit already ran. Start the batch
tier on the join commit at once. The accepted cost: a fault from the
combination shows at the batch tier and may need a bisect.

For batch checks the parent below is the previous confirmed step.
For an unwanted screen difference follow [case selection](#case-selection).
Bisect other differences to find the unit and hold or repair it. Confirm the step only after the batch tier passes.

With a coordinator, the unit worker reports each batch check as
“not run in this unit, run at the batch tier”. Without a coordinator,
the worker runs both tiers against the task parent.

`device_control`, the comparison build (`XP_FBF_COMPARE=1`), its port gate
and its stack audit belong to the batch tier only. A task card names the
unit checks and no more. For a unit that changes serial control or
comparison code, use the [feature checks](#feature-checks).
A unit that renames, moves or removes a function follows the
[name review](../../test/stack_routes/README.md#names-that-the-audit-pins).

For the exception to the emulator and heap checks at either tier, see
[firmware-identical builds](#firmware-identical-builds).

### Code quality

Use a clean checkout of the revision under test, the
[toolchain setup](../../docs/contributing/rust.md#toolchain-and-offline-setup)
and the CI dependencies, including QRCode and libc++
(`.github/workflows/ci.yml:26`, `.github/workflows/ci.yml:94`,
`.github/workflows/ci.yml:270`, `.github/workflows/ci.yml:315`,
`.github/workflows/ci.yml:354`).
Run from the repository root with clang-format 21 on PATH. Another major
version can format differently: report the version you used.

```sh
export RUSTC_BOOTSTRAP=1
./bin/clang-format-fix
git diff --exit-code
(cd rust && cargo fmt --check)
python3 -m unittest discover -s test -p test_firmware_stats.py
node --test test/firmware_comment.test.js
(cd rust && cargo test --locked --workspace)
cmake -S test -B build/test -G Ninja -DCMAKE_BUILD_TYPE=Release
# For the whole lane at the join or on a different batch commit:
CCACHE_NODIRECT=1 test/run_host_tests.sh default build/test
```

Manual CI dispatch uses `test/run_host_tests.sh full build/test`. On
macOS add `-DXP_TEST_NM=` with the path of the Rust toolchain's `llvm-nm`
to the `cmake` command: the system `nm` cannot read the Rust objects, and
`reader_lifecycle_abi` then fails on any revision.

The configure Python must have Pillow.
[The lane page](../../test/host-test-lanes.md) says how to select it.
Name the `ui_screens` test and the number of tests that it ran in the
result of the lane. Report a lane configured with
`-DCRUST_TEST_ALLOW_NO_PILLOW=ON` as `ui_screens discovery not run`.
It does not count as a passed default lane.

<a id="short-rerun"></a>
<a id="host-tests-of-a-unit"></a>
**Host tests of a unit.** On the last commit run every default-lane test
that reads a changed file, every test the unit adds or changes, every test
the task card names and every test that failed on an earlier commit of the
unit. After configuring the test tree, run this from the repository root:

```sh
python3 test/select_tests.py BASE HEAD --build build/test
```

Use the task parent for `BASE`. Add `--also NAME ...` for card tests and
`--failed FILE` for earlier failures, one test name per line. The
[selector](../../test/select_tests.py) searches CMake files, test programs
and scripts under `test/` for each changed path, file name and folder path.
It checks both names of a rename and uses the folder with common names
such as `mod.rs`. It follows includes and imports until it finds no new
readers. For `scripts/idiom.lock` it looks for `idiom_ratchet`.

The search can miss a test that walks `rust/` or `src/` without naming the
file, or links the Rust archive without naming a source. Check the
`no reader` lines. Build only what the selected tests need. Add `--targets`
to list build outputs named in their commands and environments. With
Ninja, other paths such as scratch folders go to standard error. Build
the outputs with `ninja -C build/test PATH ...`. If a test opens an unnamed file and
fails, add the missing target and rerun the test. Use `--ctest` after the
build to print the CTest command.

Report the commit, test count and results. With a coordinator report
`whole default lane: not run in this unit, run at the join`.
The join runs the whole default lane once on its last commit. The batch
tier runs it again only on a different commit. Without a coordinator run
the whole lane once on your last commit. For the whole lane set
`CCACHE_NODIRECT=1` for both the build and CTest as explained on
[the lane page](../../test/host-test-lanes.md). Report the commit and
test count. A reader the search missed can fail at the join. The join
names the unit and that unit repairs it. A test that also fails on the
parent is inherited. Show it on the parent, report it and repair it only
if the task card says so.

The default lane excludes the mutation lane
(`test/run_host_tests.sh mutation build/test`). Run the mutation lane at
the batch tier when a unit of the step changes an owner tested by a test
with the label `mutation`, or a sensitivity harness. Run the whole lane
once before a release or RC. Report the number of its tests.

At the batch tier run full static analysis in a clean checkout of the same
revision. The command is [pio_check.py](../../scripts/pio_check.py), which runs
`pio check` in parallel. Like the [CI job](../../.github/workflows/ci.yml#L39),
reserve a package cache for checks only. Use physical paths (on macOS, `/private/tmp`
for `/tmp`) so PlatformIO can recognize and skip package headers.

```sh
PLATFORMIO_PACKAGES_DIR="$HOME/.platformio/cppcheck-packages" \
PLATFORMIO_BUILD_DIR="$(pwd -P)/.pio/check" PLATFORMIO_RUN_JOBS=4 \
python3 scripts/pio_check.py --jobs 4 --fail-on-defect low --fail-on-defect medium --fail-on-defect high
```

With a framework cached by `pio run`, the check can skip C3 code because
`check_skip_packages` hides the framework's `sdkconfig.h`. The separate
cache lets the check generate `.pio/check/default/config/sdkconfig.h`
and use CI's include paths. Adding a C3 define by hand keeps the wrong
include paths.

If the check reports findings in files you did not change, repeat it on
the parent with the same command before you call them inherited or new.
Outside CI's Linux image the command can fail on the unchanged code as
well. The gate is then
that the sorted findings of parent and candidate are identical and none is
in a changed file; report the counts.

### Feature checks

A unit that changes code behind `serial-control` or `simple-band-compare`
runs `cargo check` with that feature on the C3 target. The other features
are those of the `default` profile (`scripts/build_rust.py:113`). Run the
line for the code that changed. Each one stands for a build that only the
batch tier makes.

```sh
export RUSTC_BOOTSTRAP=1
C3=band-only,display-ssd1677,display-uc8179,display-uc8253,display-uc8279-x3,display-uc8279-x4,ssd1677-resident,sd-font-catalog,complex-shaping
check() {
  (cd rust && cargo check --locked --offline -p xp-ffi --target riscv32imc-unknown-none-elf \
    -Zbuild-std=core,alloc --features "$C3,$1")
}
check serial-control
check simple-band-compare
```

This checks the Rust code only. It does not find a C++ error, a link error
or a missing port edge in these profiles. The batch tier finds those.

**Every board.** A unit that changes Rust sources also shows that the
Rust code compiles with the feature set of every board profile in the
[CI matrix](../../.github/workflows/ci.yml#L103). Run one `cargo check`
for each distinct set, on the target of that board. The feature set of a
profile is the one that [the build hook](../../scripts/build_rust.py)
passes to Cargo. Run `~/.platformio/penv/bin/python scripts/check_board_features.py`.
The hand-back names each command and its result. Like the checks above,
this checks the Rust code only.

### Build, size and stack

For the linked X3 audit put the RISC-V toolchain on PATH as in the
[audit guide](../../test/stack_routes/README.md).

```bash
set -euo pipefail
pio run -e default | tee pio.log
python3 .github/scripts/firmware-stats.py pio.log default "$(git rev-parse HEAD)" \
  .pio/build/default/firmware.bin "$(git rev-parse HEAD^)" > firmware-stats.json
python3 scripts/check_rust_ports.py --ssd1677-resident
python3 test/stack_routes/audit.py --elf .pio/build/default/firmware.elf --out build/stack-audit
```

Replace `HEAD^` with the parent for the tier you are running.
Build the parent the same way and compare the two results. Build the two
`default` images one after the other. Profiles with `custom_sdkconfig`
rebuild framework packages that all checkouts on a machine share, and such
a rebuild can change the image by several kilobytes. If any other profile
was built between the two, build both again before comparing sizes. Ordinary
development builds include the branch and commit in the version. For
comparable `default` builds, use the same toolchain, framework cache and
local settings in two clean checkouts. Set `CRUST_CHECK_BUILD=1` on both
build commands. Record the revisions separately.

```sh
CRUST_CHECK_BUILD=1 pio run --disable-auto-clean -e default -j 2
```

This keeps the configured base version and replaces the Git suffix with
`-dev-check`. It fixes build timestamps and the cached app descriptor's
project name and trims checkout and package paths in C, C++ and Rust. Leave the variable
unset for normal development. It also affects `ui_oracle`, so set it for both
images there too. Release profiles ignore it and keep their configured
versions.

Firmware and host builds use a compiler cache only when `ccache` is on PATH
or `CRUST_CCACHE` names it. On the Mac mini it is in
`/tmp/crust/keep/ccache/bin`. Put that directory on PATH. The cache does not
change the image, see [repeat less work](../../scripts/gate.md#repeat-less-work).

<a id="comparison-image"></a>
**Comparison image, batch tier only.** `scripts/gate.py` does not build this
image, so a passed gate run says nothing about it. Build `default` with
`-DXP_FBF_COMPARE=1` in a build directory of its own. Then run its port gate
and its stack audit. The audit takes its reference from the repository. Do not
give it `--unit-base-audit` with an audit of the current `default` image: that
option accepts only an audit of the pinned `5caf54ee9` image and stops on any other.

```bash
PLATFORMIO_BUILD_DIR="$PWD/.pio/fbf" PLATFORMIO_BUILD_FLAGS=-DXP_FBF_COMPARE=1 \
  pio run --disable-auto-clean -e default -j 2
python3 scripts/check_rust_ports.py --ssd1677-resident --fbf-compare --build-dir .pio/fbf/default
python3 test/stack_routes/audit.py --elf .pio/fbf/default/firmware.elf --out build/stack-compare \
  --screen-mode compare
```

Keep generated reports out of commits. Read both stack reports, including the
inherited excesses, and never raise a ceiling. Report
[stack routes, image size and static RAM](hardware-resources.md) against
the parent, with a one-line reason for each increase.

At the unit tier, a change specific to one board family also needs a build
of one profile of that family. At the batch tier build every profile in the
[CI matrix](../../.github/workflows/ci.yml#L103). For profiles other than
`default`, a successful candidate build is enough unless you need the
proof below.

### Firmware-identical builds

Make [check builds](#build-size-and-stack) of `default` for the parent and
the unit. Set `BEFORE` and `AFTER` to their respective `.pio/build/default`
directories. Compare the BIN and ELF in PlatformIO's Python environment
(ELF needs `pyelftools`).

```sh
python3 scripts/compare_firmware.py "$BEFORE/firmware.bin" "$AFTER/firmware.bin"
python3 scripts/compare_firmware.py "$BEFORE/firmware.elf" "$AFTER/firmware.elf"
shasum -a 256 "$AFTER/firmware.bin" "$AFTER/firmware.elf"
```

There are two proofs. Either one makes the unit firmware-identical.

**Whole files.** Both comparisons above report `identical firmware`
(exit 0). The tool masks nothing. For differences (exit 1), it gives a
byte count and first offset per section or segment using the first file's
layout. Input errors exit 2.

**Loaded image.** Use this proof when the BIN is equal and the ELF differs
only in parts that the chip does not load, such as debug information and
symbol tables. A moved source line has this effect. All five must hold:

1. The BIN comparison reports `identical firmware`.
2. The ELF comparison with `--loaded` reports `identical loaded image`
   (exit 0). It compares the entry point, every allocated section and every
   load segment. Its second line, `outside loaded image:`, names the other
   sections that differ.
3. The stack audit passes on the unit's ELF, and `compare_audits.py`
   reports `no difference` against the audit of the parent's ELF. The audit
   reads call-frame information, which the chip does not load. Make both
   audits with the audit tools of the unit's tree.
4. The port gate on the unit's build reports `0 errors`, and its inventory,
   summary and dynamic lines equal those of the parent's build.
5. Check builds of `ui_oracle` for the parent and the unit have BINs that
   report `identical firmware`. The emulator runs this image.

```sh
python3 scripts/compare_firmware.py --loaded "$BEFORE/firmware.elf" "$AFTER/firmware.elf"
python3 test/stack_routes/compare_audits.py "$BEFORE_AUDIT" "$AFTER_AUDIT" --spare 256
python3 scripts/compare_firmware.py "$BEFORE_ORACLE/firmware.bin" "$AFTER_ORACLE/firmware.bin"
```

Do not shape or format source to make an ELF equal. Run the normal checks
if neither proof holds or even a version string differs.

Each proof shows equality only for the profiles that it compares.
For a change specific to another
board family, also compare that family's profile the same way or run the
normal checks. `CRUST_CHECK_BUILD` affects `default` and `ui_oracle`, no other
profile.

For a firmware-identical unit, skip the unit's emulator cases and
heap measurements. With the first proof report
`skipped, firmware byte-identical to parent` with the comparison commands
and both SHA-256 hashes, and report image size, static RAM and stack
numbers as unchanged by proof. With the second proof report
`skipped, loaded image identical to parent` with the commands, the line
`outside loaded image:`, and the SHA-256 hashes of both BINs, both ELFs
and both `ui_oracle` BINs. Then report image size and static RAM as
unchanged by proof, and the stack numbers from the audit comparison.
With either proof still run formatting, Rust tests, the
[host tests of the tier](#host-tests-of-a-unit) and the port gate on the
built image. A unit runs its own tests and a join runs the whole lane.

At the batch tier, you may skip the emulator matrix and heap pairs only
if every unit is firmware-identical by one of the two proofs and the step
tip passes one of them against the previous confirmed step. Use the report
line of that proof with the commands and hashes for the step. Run all other
batch checks.

### Heap

On the affected screens report free heap, minimum free heap and largest
block against the parent and explain any loss. There is no fixed threshold.
At the batch tier the proof of an
[accepted class](#accepted-classes-at-the-batch-tier) explains a loss in
that class.
Measure internal memory and PSRAM separately, including a warm repeat and
the return to the starting screen. Record board, settings, revisions,
workload and inputs. These numbers come from the emulator run or from a
device pass; without either, report them as not measured.

On a device, attribute a heap difference between two images to code only
when the version text cannot explain it. Release images of one version
number carry the same version text. A development image carries its branch
and short commit in the version text. The firmware stores and draws the
text. Measurements showed that different text lengths change free heap.
With a menu font from the SD card, even texts of the same length changed
free heap. Compare two development images only when their version texts
are equal, or when the texts have the same length and the menu font is
the built-in one. In every other case confirm a difference on images that
meet this condition before you attribute it to code. Give both version
texts and the menu font in the hand-back. Measure parent and candidate
in one sitting and alternate the images. Record the battery text of the
frame at every heap stop.

### Emulator comparison

Install the latest eink-qemu release using the prerequisites in the
[screen oracle guide](../../test/ui_screens/README.md#prerequisites-and-build).
The command writes `EMULATOR_DIR/emulator-identity.json` for use as `EMULATOR_JSON`
in both captures below.

```sh
python3 test/ui_screens/setup_emulator.py --out EMULATOR_DIR
```

Take a parent image and parent captures from [the store](../../scripts/gate.md#the-store)
(`gate_store.py get-image`, `gate.py --store`), and use `--fresh` for repeats.
Before you capture a parent again, copy the entries that
[another machine](../../scripts/gate.md#several-machines) already has:

```sh
python3 scripts/gate_store.py sync --store /tmp/crust/store --from HOST:/tmp/crust/store
python3 scripts/gate_store.py sync --store /tmp/crust/store --to HOST:/tmp/crust/store
```

Run both after each publication. For an empty machine of the same host type use
`gate_store.py export --commit PARENT --out FILE` and `import FILE`. Exit 1 means
that an entry was refused or incomplete. Report a refused entry and do not
delete it.

Run comparisons in parallel, including real loopback transfers, web,
live OPDS, plugin, Hub and NTP cases. Share one pool across all jobs on
the machine. Limit the slot count to two thirds of the cores, rounded
down. That is 12 slots on the 18-core MacBook, 8 on the 12-core Mac mini
and 5 on an 8 vCPU VM. Count each running emulator, so a simultaneous
parent and candidate take two slots. Run one short throughput check on
each new machine before setting the pool size.

For a pool of N slots, hold an exclusive `flock` per emulator on a free
file from `/tmp/crust/emulator.slot1` through `/tmp/crust/emulator.slotN`.
Release it when the emulator exits and leave the file in place. Reserve
one slot per concurrent matrix shard.

On a shared machine a worker never holds more than four slots. It never
holds a slot while it waits for another. To take several slots, try each
without blocking. If one is busy, release all of them and try again later.

The [OPDS transfer test](../../test/ui_screens/README.md#opds-transfers-on-a-loopback-server)
requires eink-qemu 0.10.1 or later. Assign a distinct fixed port per slot
and reuse the same slot and port for both builds in sequence. Keep request
validation and both refresh count checks. The `book`, `cover`, `license`,
`sign-in` and `failed` cases use `guest-http` to deliver complete responses
one guest millisecond after each request. The `cancel` case streams its
reply while it polls the guest clock over QMP, so it uses ordinary NAT.
Incoming web clients and NTP do not use guest HTTP forwarding.

#### Case selection

Before capture record revisions, step number, changed files, affected callers,
groups, supplements, axes, expected changes and omissions. Use the union of
both revisions' [coverage maps](../../test/ui_screens/coverage.json), task
cards and actual consumers, including Rust, generated inputs and callbacks.
Map indirect and unmapped paths by hand. At the batch tier expand an
uncertain family fully. If its reach is unknown, run the
[coverage core set](#coverage-core-set).
No timing cap overrides coverage.

**Unit.** Run all [rows proven on the Mac](#rows-proven-on-the-mac) of
each family the unit touches. On the emulator use X3 where supported.
Use a parent pair for each case. Take the parent capture from [the store](../../scripts/gate.md#the-store)
when it has the case. Report paired heap on every emulator case.
Run only the following cases:

1. Every case that must show the wanted change, including error, cancel,
   commit, replay, warm entry and return where applicable.
2. One parent pair per affected screen for heap, with the entry, a warm
   repeat and the return. A unit meant to change no output runs only
   these pairs, plus the C3 checks below when they apply.
3. The [displayed source checks](#displayed-source) for a drawing change
   on a C3 board.

Choose the cases for a wanted change as follows.
For an isolated data or action change with a shared implementation,
use normal portrait and the ordinary fixture theme. Exercise each distinct
branch. Include both polarities for drawing, gray, inversion, refresh, panel
or replay. Use all relevant orientations and remaps for input and drawing,
all affected styles for layout, metrics, fonts and installation. Include
real transfers for changed service flows and ordered effects for persistence.
Keep explicit card cases. Report a source line for every reduced dimension.

The batch tier runs every other reachable case once per step on the joined
image under the step rules below. An unwanted difference can first appear
there. The coordinator runs the differing cases on each unit's last commit
to find the unit that made the change. That unit repairs it.

**Before a move.** A unit that moves code into another function, file,
crate or language first shows which cases execute the lines that it will
move. Do this on the parent image before the move. When the task card
names execution records of the last confirmed step, use them. Run a case
only for a function that no record reaches. List the functions
that hold those lines. For each one name a case that executes it, or a
host test. For a function that nothing executes, add a case or a test in
a first commit of the unit, or name it in the hand-back with the reason.
Then move the code. The list after the change stays required at both tiers.

**Step.** Recompute that union on the stack, including joins. Repeat its
cases, or the core plan below, against the previous confirmed step. Always include the fixed
[guard actions](../../test/ui_screens/guards.json) and the rotating slice.
Run the [selector](../../test/ui_screens/README.md#planning-a-step) before
capture. Record caller additions and the reason that it prints for a core
or full plan.

- For the timeout actions check the saved minutes after Confirm, starting
  at 30. Down and Up give 31 and 25 on X3, 25 and 31 on X4. Count both
  Details and Confirm refreshes on OPDS. When X4 is selected, check automatic
  XTC restart there for DSLEEP and ordered SD operations even when final files match.
- Include launch and update variants for affected entries, manifest,
  cache and recovery paths. For service, session, timing, storage or shared
  transport changes run the full relevant service supplements, including
  real loopback, installed plugins and simulated clock sync as applicable.
- Run the entire cold, warm and wake set for changes to sleep, power,
  restart, storage, persistence or shared lifetimes. For shared rendering,
  input, allocator, ABI, SDK, build or harness changes run the coverage core
  set, and name the groups and families that the change affects most.
  Include expanded themes for changed style consumers.
- Use the expanded theme set below. For the remaining stock, theme
  and supplemental cases take the bucket
  equal to the integration step number modulo 8. The bucket is the integer
  SHA-256 of the UTF-8 case name without a newline modulo 8. Use a stable
  suite prefix for supplements. Without a step number run the full set.
  Record IDs and actual coverage. Identical inputs, probes, builds, traces
  and assertions may share a capture. A missing required case is not a pass.

Expand themes 0 through 4 for keyboard-layers, bookmarks, files, koreader,
library-search, opds, wifi, wifi-populated, general, display, controls,
reader-settings, reader-text, library-settings, bluetooth, clock, status-cache,
fixture-settings-home-button, theme-picker, home-theme-0 through 4,
fixture-opds-browse and both fixture-frontlight groups. Leave out a case that
[repeats another planned case](../../test/ui_screens/README.md#theme-cases-that-repeat-another-case).
Use supported variants only. Include new families as they are added.

<a id="coverage-core-set"></a>
**Coverage core set.** When a changed file is shared or its reach is unknown,
the selector plans a `core` set. A unit uses the plan to find its own cases.
The batch tier runs the plan. It has the
guards, the groups that you name with `--review` or `--include`, the rotating
slice, the [core set](../../test/ui_screens/README.md#coverage-core-set) and the
[lane cases](../../test/ui_screens/README.md#lane-cases). In its
recording the core set executes each function that any capture.py case executes
at least three times (or as often as the matrix does), each 16-byte code block
at least once, and each group at least once on each board.

- **This is weaker than the full matrix.** A fault that needs a rare
  combination of state and no new code can pass the step and appear only at
  the release. The supplement families (launch, update, sleep, wake, web and
  the others) have only the cases of the lane set, which reach each recorded function once.
  If you do not name a family, only its guards, lane cases and slice run. The
  selector prints the runner of each case. Do not skip the lane cases. The rules above for service, session,
  timing, sleep, power and storage changes still apply: name those families.
- **A changed file's own groups run only in part unless you name them.** The
  selector prints each mapped group that runs in part, with its number of
  cases. Name it with `--review` or `--include`, or accept it by name in the
  hand-back. A change with no shared or unknown file keeps all its mapped groups.
- The selector refuses a core or lane set that is more than eight steps old or
  that does not match the case matrix, and a core set that lacks a group on a
  board. Derive the set again,
  or force the full matrix with `--full REASON`. Never edit the set by hand.
- With each core plan, list the functions with a changed source line that no
  selected case executes (`core_set.py unreached`). “Changed” means a line of
  `git diff` in the line table of the image, also inlined, not a difference in
  the machine code. For each one add a case that reaches it, or name it in the
  hand-back with the reason and its host test. Do this at both tiers.
- A release and an RC run the full matrix, never the core set.

**Before release or RC.** Select with `--full`. Run the complete stock matrix,
expanded theme families and all launch, update, sleep, restart, failure and service
supplements on X3 in both polarities with paired heap.
Include every supplement used since the last qualification. Compare with
the previous qualified release using one harness. Recheck against the
previous confirmed step to localize any unexpected result. Preserve the
firmware-identical exception only with proof against the relevant base.

For a difference retain the first pair, repeat as described below and expand
the whole implicated family on X3, both polarities and supported
orientations and styles before clearing it. Apply all existing evidence
and stop rules. Report unsupported states and outstanding hardware checks.

Use capture.py and compare.py with the same explicit case selections
on both sides. Include extra cases when the CLI cannot express the exact
subset. The stock clock group is X3-only.
Use identical version text and the complete [local activity fixtures](../../test/ui_screens/README.md#local-activity-entry-fixtures)
including the update source and flags. In each worktree build `default` first,
then `ui_oracle` as shown in the guide. Both build paths below point to the
corresponding `.pio/build/ui_oracle` directory.
Use the same emulator identity and fresh output directories outside the
repository. Replace the uppercase arguments with paths.

```sh
python3 test/ui_screens/matrix.py --jobs 3 --build PARENT_BUILD --emulator-identity EMULATOR_JSON --out BEFORE
python3 test/ui_screens/matrix.py --jobs 3 --build CANDIDATE_BUILD --emulator-identity EMULATOR_JSON --out AFTER
python3 test/ui_screens/compare.py BEFORE AFTER --json RESULT
```

If the full matrix does not complete on the parent, run it group by group,
compare the groups that capture on the parent, and report how many groups
were compared and which were not. Do not edit committed fixtures to make a
capture pass; a local patch applied to both sides is allowed and must be
named in the hand-back.

<a id="repeat-captures"></a>
A change that should not alter any screen must give identical pictures and
identical refresh sequences. Keep the first result. At the batch tier a
wanted difference needs no repeat if the unit reported the same case with
the same pictures and refresh sequence. Two readings on two images agree.

For any other difference, before attributing it to a commit, take one
fresh parent capture and one candidate capture with the same inputs in the
ordinary parallel schedule. If the fresh parent matches the stored parent
and the candidate differs again, the difference repeated. Take two more
parent captures only if the fresh parent differs from the stored parent.
Report the first result, whether the
difference repeated and whether the parent varies against itself.
See [comparisons and checks](#comparisons-and-checks).
For an intentional screen change, list each differing
state and show that nothing else differs.

#### Network heap comparisons

Pixels, refresh kinds and counts, and wire bytes are always strict. The
rest of this section is about heap marks. They can vary between runs of one
build in the network groups (Wi-Fi, catalog, transfer, update and sync).
[network_heap.py](../../test/ui_screens/network_heap.py) holds the list of
these groups and applies the rule below to every group. The offline fixtures
listed there are not network groups.

In the unit tier and in a join, take one run per build, then record and
report the marks of the network groups. They do not stop or fail the unit.
Pass `--record` to `network_heap.py` and `guard_pair.py`. The batch tier
judges these marks by the rule below against the previous confirmed step,
without `--record`. The accepted cost: a real network heap loss is found one
step later. Heap outside the network groups is judged at every tier.

The rule:

- Judge free heap and the largest free block at each mark, and the peak in
  use of each boot. The peak comes from the allocator trace
  (`eink-qemu run --trace`). Trace both builds, or none.
- Record the summed minimum free heap and never judge it. It adds the low
  marks of separate heap regions, so it moves when a block lands in another
  region. If it is lower and the peak is not higher, the class is placement.
- Without a trace, a recorded minimum that is lower by more than the limit
  is not a result. Take the same runs again with `--trace`.
- A better value on the candidate is never a stop.
- Several runs of a build give a range. A candidate whose worst run is
  inside the range of the parent passes.
- A value outside the range is a small rise up to `RISE_LIMIT` in the
  script and a rise above it. Report the bytes of both. Only a rise stops.

Take one run per build first. If a network group has a rise, extend to
three runs per build, then to six parent runs and three candidate runs.
This is the whole procedure for a disputed mark. Any other group is judged
on the first pair. Report the table of the script. Stop and report to the
coordinator if a rise remains.

At the batch tier this stop holds the step. Continue the run even when a
picture, a refresh, a stored file or a heap mark differs. Record the row
and repeat it as the rules above say. If the row is in an
[accepted class](#accepted-classes-at-the-batch-tier) and its proof holds,
report it with the proof. Otherwise send the question to the coordinator.
Go on with the other rows. Confirm the step only when every row is equal,
is in an accepted class with its proof, or the coordinator has accepted
the difference.

Before a release or RC trace all runs and take three runs per build for
every network case, also when the first pair is equal (`--release`).

An X4 logged panel duration that differs by 1-2 ms with identical bytes
is a known emulator measurement artefact (the BUSY deadline floors to
whole milliseconds) and is not a difference.

#### Accepted classes at the batch tier

Some rows differ at the batch tier for a reason that is known and is not
the change. A row in one of the classes below passes without a question to
the coordinator when its proof holds. Report each such row with the name
of its class and the proof. Every other differing row stays a question,
as the paragraphs above say. The classes do not hold in the unit tier or
in a join.

**Inside the parent range by placement.** A free heap mark of a case
outside the network groups differs between parent and candidate. The row
is in this class when all four hold:

1. The case was repeated. There are at least two parent readings and two
   candidate readings, all with the allocator trace.
2. The candidate readings are equal at this mark, and at least one parent
   reading equals them.
3. On every reading the live requests at the mark (count and bytes), the
   peak in use of the boot, the recorded minimum and the largest free block
   are equal.
4. Between all readings the free heap at this mark differs by at most 64 bytes.

Give the readings, parent first, and the request whose charged size moved
if the trace shows it. A difference that no parent reading shows is not in
this class, however small.

**Fixture time.** Three cases store a time or a counter that the run itself
writes. So a stored file can differ between two runs of one build. Each
case passes only with its own proof, and only for the field that the table
names. Take the proof from at least two parent readings that differ in that
field and two candidate readings.

| Case | What differs | Proof |
| --- | --- | --- |
| `exercise/x3-epub-png-cover` | The file time in the name of the book's cache folder under `/.crosspoint/`, and with it `recent.json` | The time differs between the parent readings too. Each thumbnail has the same SHA-256 on every reading. `recent.json` is equal on every reading after the time in the folder name is replaced by one value. Every other file, picture, refresh and heap mark is equal. |
| `exercise/x3-outbox-rotate` | The boot nonce and the event times in the plugin queue file | The raw files differ between the parent readings too. `queue_bytes` in [plugin_service.py](../../test/ui_screens/plugin_service.py) accepts each raw file and returns the same bytes for every reading. Everything else is equal. |
| `sync/x3-o0-d0-sleep` | The length of the sleep session, 15 or 16 seconds | [sync_lane.py](../../test/ui_screens/sync_lane.py) accepts these two values and compares every other field. Another length is a difference: repeat the case and ask. |

The list is closed. Another case with such a field is a question first
and then a new row here.

### VM evidence and waits

- A batch tier result from boat VMs is final evidence when the emulator
  identity, images and case list are the same. Do not repeat it on a Mac.
  The file hashes in `emulator-identity.json` differ between machines, so
  compare `release_version` between a VM and a Mac.
- Wait for the end of a job (process exit, file or notification), not for a
  fixed time.
- Lock each reference worktree with `git worktree lock`. A cleanup skips every
  worktree that `git worktree list` shows as `locked`.
- Before you delete the worktree or VM of a finished worker, copy its session
  transcript to the coordinator's notes, to the path named in the card. Never
  commit it. Claude Code keeps it on the machine where the worker ran, in
  `~/.claude/projects/<worktree path with each / as ->/<session id>.jsonl`.
  Copy the directory `<session id>/` next to it too, if there is one.

### Panel uploads

For a change to what a panel receives, neither the emulator pictures nor
screenshots can judge the physical result. Require transfer byte equality
including commands, order and chip-select boundaries, except for decided
differences and [corrected pictures](display.md). Compare refresh kinds and
counts too. Record traces by controller and put a visual check for each
affected controller on the hardware list. A pass on one controller never
qualifies another. Report hardware as pending until checked. The visual
check covers ghosting, gray levels, borders and inversion.

### Displayed source

An emulator panel capture cannot tell whether a screen can be drawn again
from its displayed source. The firmware screenshot, a sleep picture over
the screen and a popup above the screen all need that source. For a change
to how a page, a list or a popup is drawn or recorded on a C3 board, run
these checks in the emulator. Use X3 where supported.

1. A firmware screenshot (the BMP on the card) equals the panel picture.
2. A transparent sleep picture over the screen shows the screen underneath.
3. For a list or a popup, start cold with a menu font from the SD card.
   Check both upright and in landscape. The firmware screenshot works
   right after the first entry, and a popup above the screen draws.

The pairs `exercise/x3-picture-*`
([lane cases](../../test/ui_screens/README.md#lane-cases)), the host test
`replay_ownership_picture` and [sd_list_replay.py](../../test/ui_screens/sd_list_replay.py)
show how. Report each of the three as run, or as not applicable with the
reason.

## Devices and privacy

Hardware runs on the maintainer's schedule and is not a gate before the
next unit. Do not flash a device or open a serial port unless the task says
so. Keep a checklist with expected results and failure signs. Only one
agent may use a device at a time. Automated passes use no button presses
and no deep sleep unless the maintainer agrees. Follow the
[privacy rules](../../AGENTS.md#rules-that-always-apply) for every log
and fixture. Use all orientations and relevant remappings for changed
input or drawing. Back up progress before testing cache regeneration.

Before a device or emulator run that saves anything, take a snapshot of
the card files that a save can append to or rewrite. Keep the snapshot
outside the repository, with the size and SHA-256 of each file. Never
copy it into a log or a report. At the end of a device pass, restore
these files, verify size and SHA-256 and delete the snapshot. Do not read
or print content that the pass did not write. Report records that an
older pass left. Remove them only on the maintainer's word.

## Compact build output

Preserve the exit status and save redacted output outside the repository.
Report the target, result and log location. Inspect the relevant failure
context. A failed setup leaves the build unchecked.

## Debugging Crashes

Use serial traces to establish the failure path before changing resources.

- Heap/OOM: measure `HalMemory` internal/PSRAM statistics and largest blocks
  before/after the operation; account for peak coexistence, allocation failure,
  and activity cleanup. See [resource rules](hardware-resources.md#the-resource-protocol).
- Stack: inspect call chains and `uxTaskGetStackHighWaterMark()`; adjust stack
  or buffer placement from evidence, not a copied task size.
- Task lifetime: follow [activity cleanup](ui-activities.md#activity-lifecycle-and-memory-management)
  and shutdown before destruction; inspect shared-state synchronization.
- Cache corruption: reset only affected data after backup and check the
  [format contract](generated-files-cache.md#cache-file-format-versioning).
- Watchdog: inspect blocking I/O and loops against the configured timeout;
  preserve task scheduling/yield behavior when changing the work.

## CI/CD Pipeline Awareness

Inspect current matrices under `.github/workflows/` before claiming board
coverage. Preserve pinned core/packages and patches. Release/RC board-specific
asset naming must agree with OTA discovery. Fix existing CI failures affecting
the change before handoff.

CI builds the release image (`gh_release`) on Linux in every run and checks
its size budget and its stack bounds. When that check or the check of
`default` fails, the run keeps the image, the ELF, the map and the audit
output as an artifact named `audit-failure-…` for 30 days. A unit that
changes a file under `.github/` names the run that proves each change: a run
of the changed commands on Linux, and a named run on GitHub for conditions,
artifacts and runners. After a release, download the `elf-map-…` artifacts
of the release run within their 90 days, check the SHA-256 of each ELF
against bytes 0xb0 to 0xcf of its published file, and keep the files with
the release record.

## Serial Monitor Options

Use `python3 scripts/debugging_monitor.py` for enhanced logs or
`pio device monitor` / the IDE monitor. Device access and measurements remain
within the authorized task.

## Live Debugging Patterns

See `lib/Logging/Logging.h:73`. Use `LOG_DBG` for measurements, `LOG_LEVEL=2` for debug logging, and
`logSerial.flush()` when a crash may lose buffered output. Task stack diagnostics
use `uxTaskGetStackHighWaterMark()`; heap diagnostics follow `HalMemory`, not
a combined free-byte reading. The enhanced monitor plots PSRAM separately when
those log values are supplied.

## Comparisons and checks

These rules say how to judge a comparison between parent and candidate.
They are applied by the agent, not enforced by a script: the cited
harnesses supply the observations for specific workloads.

Preserve ordinary screen behaviour and pixels. Keep native reference sources as test-only
text outside include paths and remove unused copies.
See `test/simple_screen_wire/verify.py:151`.

Where a screen family has recordings, they are its output reference.
Timing comparisons, paced inputs, release bursts, hardware sessions and
diagnostic builds stay live comparisons with the parent. Remove a family's
frozen C++ comparison base and its test features only in the unit that
moves the family, after its cases pass against the recordings
([decision 4](../../docs/decisions/04-recordings.md)). Shared clients of
a reference, the paragraph goldens, the text shaping references and the UI
comparisons stay until reference data exists for them. A recording never
replaces a physical check.

When a change moves frozen results on purpose, update them in the same
unit, in a commit of their own. This includes pictures, digests and golden
files under `test/`. Show in the hand-back that only the intended part moved.

Accept only a known timestamp field inside each run’s own save interval, inclusive after
rounding both endpoints down to whole seconds. Keep the raw difference and require every
other byte, name and screenshot to match.
See `test/ui_screens/compare.py:12`.
Three cases with a stored time have a class of their own at the batch
tier, see [fixture time](#accepted-classes-at-the-batch-tier).

If paired emulator timings exceed the task limit, run three interleaved pairs
under controlled load. Accept a candidate median in the parent range or
an increase within both 0.5% of the parent median and 25 ms. Apply this
comparison manually and report medians and ranges.
See `test/ui_screens/matrix.py:16`.

Pace a non-repeatable input only after three identical parent controls show
variation. If those agree but the strict pair differs, try up to six more
controls. Preserve the raw captures and check manually. Use the
same guest event on both sides, keep prior waits and raw results, and compare all frames,
refreshes and allocations from boot.
See `test/simple_screen_wire/verify.py:98`.

Require exact release burst bytes unless paint duration changes on that route. In that
case keep refresh count, kinds, order and final frame identical, match each intermediate
frame to the same base state, compare paced transitions byte for byte against the base and
report burst splits and key-to-first-byte timing.
See `test/simple_screen_wire/verify.py:151`.

Match hardware, settings, workloads and timing windows in the same session. For major
ownership changes include an upstream comparison and record physical and emulator results
separately.
See `test/ui_screens/matrix.py:16`.

Compare diagnostic builds against the base with a refresh wait between inputs and report
raw burst discrepancies separately. Keep publication and input scheduling unchanged.
See `test/simple_screen_wire/verify.py:144`.
