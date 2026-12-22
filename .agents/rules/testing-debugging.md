# Verification

There is no human code review. These checks are the gate. Run them on the
final commit for each tier. Report a check that could not run as not run,
with the reason.

## Testing and verification workflow

| Change | Checks |
| --- | --- |
| Documents only | Inspect the diff, resolve links and anchors, check examples against the source, run the tests that read the changed files (`node --test test/firmware_comment.test.js` reads `README.md`) |
| Host-only scripts, tests or diagnostics | The above, the affected host tests, and the changed commands including a failure case |
| Anything that can affect the firmware or its build | Both tiers of [firmware checks](#firmware-checks) before merge to `develop` |

## Firmware checks

| Tier | Who and when | Checks |
| --- | --- | --- |
| Unit | The worker on every unit, against the task parent | Formatting, Rust tests, the default host test lane, the `default` build with image size and static RAM, the [port gate](../../scripts/rust_ports/README.md), the stack audit with no ceiling raised, a focused X3 and X4 emulator comparison and heap numbers on affected screens. For a change specific to one board family, also build one profile of that family. |
| Batch | The coordinator's preparation and integration workers once per integration step, on the stacked commits | All unit checks plus [full static analysis](#code-quality), every board profile in the CI matrix, the full X3 and X4 emulator matrix in both polarities and paired heap measurements. |

For batch checks the parent below is the previous confirmed step. If a
difference appears, bisect the step to find the unit and hold or repair
it. Confirm the step only after the batch tier passes.

With a coordinator, the unit worker reports each batch check as
“not run in this unit, run at the batch tier”. Without a coordinator,
the worker runs both tiers against the task parent.

For the exception to the emulator and heap checks at either tier, see
[firmware-identical builds](#firmware-identical-builds).

### Code quality

Use a clean checkout of the revision under test, the
[toolchain setup](../../docs/contributing/rust.md#toolchain-and-offline-setup)
and the CI dependencies, including QRCode and libc++
(`.github/workflows/ci.yml:26`, `.github/workflows/ci.yml:94`,
`.github/workflows/ci.yml:248`, `.github/workflows/ci.yml:287`,
`.github/workflows/ci.yml:301`).
Run from the repository root with clang-format 21 on PATH. Another major
version can format differently: report the version you used.

```sh
export RUSTC_BOOTSTRAP=1
./bin/clang-format-fix
git diff --exit-code
(cd rust && cargo fmt --check)
python3 -m unittest discover -s test -p test_firmware_stats.py
node --test test/firmware_comment.test.js
(cd rust && cargo test --locked -p xp-core -p xp-layout -p xp-gif -p xp-ui -p xp-display)
cmake -S test -B build/test -G Ninja -DCMAKE_BUILD_TYPE=Release
test/run_host_tests.sh default build/test
```

Manual CI dispatch uses `test/run_host_tests.sh full build/test`. On
macOS add `-DXP_TEST_NM=` with the path of the Rust toolchain's `llvm-nm`
to the `cmake` command: the system `nm` cannot read the Rust objects, and
`reader_lifecycle_abi` then fails on any revision.

At the batch tier run full static analysis in a clean checkout of the same
revision. Like the [CI job](../../.github/workflows/ci.yml#L39), reserve a
package cache for checks only. Use physical paths (on macOS, `/private/tmp`
for `/tmp`) so PlatformIO can recognize and skip package headers.

```sh
PLATFORMIO_PACKAGES_DIR="$HOME/.platformio/cppcheck-packages" \
PLATFORMIO_BUILD_DIR="$(pwd -P)/.pio/check" PLATFORMIO_RUN_JOBS=4 \
pio check --fail-on-defect low --fail-on-defect medium --fail-on-defect high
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
project name and trims checkout paths in C, C++ and Rust. Leave the variable
unset for normal development. Release profiles and `ui_oracle` keep their
configured versions.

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

The unit is firmware-identical only if both comparisons report
`identical firmware` (exit 0). The tool masks nothing. For differences
(exit 1), it gives a byte count and first offset per section or segment
using the first file's layout. Input errors exit 2. Run the normal checks
if proof is missing or even a version string differs.

This proves equality only for `default`. For a change specific to another
board family, also compare that family's profile the same way or run the
normal checks. `CRUST_CHECK_BUILD` affects only `default`.

For a firmware-identical unit, skip the focused emulator comparison and
heap measurements. Report `skipped, firmware byte-identical to parent`
with the comparison commands and both SHA-256 hashes. Report image size,
static RAM and stack numbers as unchanged by proof. Still run formatting,
Rust tests, the default host lane and the port gate on the built image.

At the batch tier, you may skip the emulator matrix and heap pairs only
if every unit is firmware-identical and the step tip passes the same
comparison against the previous confirmed step. Use the same report line
with the commands and hashes for the step. Run all other batch checks.

### Heap

On the affected screens report free heap, minimum free heap and largest
block against the parent and explain any loss. There is no fixed threshold.
Measure internal memory and PSRAM separately, including a warm repeat and
the return to the starting screen. Record board, settings, revisions,
workload and inputs. These numbers come from the emulator run or from a
device pass; without either, report them as not measured.

### Emulator comparison

Install the latest eink-qemu release using the prerequisites in the
[screen oracle guide](../../test/ui_screens/README.md#prerequisites-and-build).
The command writes `EMULATOR_DIR/emulator-identity.json` for use as `EMULATOR_JSON`
in both captures below.

```sh
python3 test/ui_screens/setup_emulator.py --out EMULATOR_DIR
```

Run at most three fixed-input comparisons at once. On a shared host, take
an exclusive `flock` on any of `/tmp/crust/emulator.slot1`,
`/tmp/crust/emulator.slot2` or `/tmp/crust/emulator.slot3` for the
comparison. Leave all three files in place. Heap readings of network groups
are taken from a run alone.

For **all real loopback transfers**, lock slots 1, 2 and 3 and run alone
without a build. The [OPDS transfer test](../../test/ui_screens/README.md#opds-transfers-on-a-loopback-server)
requires eink-qemu 0.10.1 or later. Its `book`, `cover`, `license`, `sign-in`
and `failed` cases use `guest-http` to deliver each response one guest
millisecond after its request. This fixes HTTP timing only. Under load
the browser can still miss the loading refresh before Details opens,
even when no request occurs during that transition. Keep both count
checks and repeat any difference alone.

OPDS `cancel` streams data while polling the guest clock over QMP and
must use ordinary NAT. Host scheduling can affect packet arrival there
and in external plugin and Hub fixtures using ordinary NAT. Incoming
web clients and NTP clock sync are outside guest HTTP forwarding.

A full run takes about half an hour with four sessions.

For a unit, select the groups for all affected screens from
[`coverage.json`](../../test/ui_screens/coverage.json) and add the groups
named in the task card. The map misses some Rust paths. In the commands
below, use `capture.py` in place of `matrix.py` and pass the same
[`--groups` selection](../../test/ui_screens/README.md#capture-and-compare)
to both captures and to `compare.py`. A focused pass covers only those
groups. For a batch, run the full matrix as shown.

Compare parent and candidate on X3 and X4, both polarities. Clock is X3-only.
Use identical version text and the complete [local activity fixtures](../../test/ui_screens/README.md#local-activity-entry-fixtures)
including the update source and flags. In each worktree build `default` first,
then `ui_oracle` as shown in the guide. Both build paths below point to the
corresponding `.pio/build/ui_oracle` directory.
Use the same emulator identity and fresh output directories outside the
repository. Replace the uppercase arguments with paths.

```sh
python3 test/ui_screens/matrix.py --build PARENT_BUILD --emulator-identity EMULATOR_JSON --out BEFORE
python3 test/ui_screens/matrix.py --build CANDIDATE_BUILD --emulator-identity EMULATOR_JSON --out AFTER
python3 test/ui_screens/compare.py BEFORE AFTER --json RESULT
```

If the full matrix does not complete on the parent, run it group by group,
compare the groups that capture on the parent, and report how many groups
were compared and which were not. Do not edit committed fixtures to make a
capture pass; a local patch applied to both sides is allowed and must be
named in the hand-back.

A change that should not alter any screen must give identical pictures and
identical refresh sequences. When a case differs, do not replace the first
result. Repeat the case once alone before attributing the difference to a
commit. For that repeat use three parent captures and one candidate
capture, as described under
[comparisons and checks](#comparisons-and-checks). Report the first result,
the repeats, and whether the parent varies against itself. For a change that alters a screen on purpose,
list each differing state and show that nothing else differs.

#### Network heap comparisons

Pixels, refresh kinds and counts, and wire bytes are always strict. For
groups that use the network (Wi-Fi, catalog, transfer, update and sync),
take heap marks from runs with no other emulator running, three runs per
build. Accept a mark when the candidate range overlaps the parent range. If
that is unclear, extend to six parent runs and three candidate runs. Stop and
report to the coordinator when the ranges are still disjoint after the
extension, when the candidate is lower by more than 256 bytes, when the
largest free block changes while the builds are otherwise stable, or when
any heap difference appears outside the network groups. An X4 logged panel
duration that differs by 1-2 ms with identical bytes is a known emulator
measurement artefact (the BUSY deadline floors to whole milliseconds) and is
not a difference.

### Panel uploads

For a change to what a panel receives, neither the emulator pictures nor
screenshots can judge the physical result. Require transfer byte equality
including commands, order and chip-select boundaries, except for decided
differences and [corrected pictures](display.md). Compare refresh kinds and
counts too. Record traces by controller and put a visual check for each
affected controller on the hardware list. A pass on one controller never
qualifies another. Report hardware as pending until checked. The visual
check covers ghosting, gray levels, borders and inversion.

## Devices and privacy

Hardware runs on the maintainer's schedule and is not a gate before the
next unit. Do not flash a device or open a serial port unless the task says
so. Keep a checklist with expected results and failure signs. Only one
agent may use a device at a time. Automated passes use no button presses
and no deep sleep unless the maintainer agrees. Follow the
[privacy rules](../../AGENTS.md#rules-that-always-apply) for every log
and fixture. Use all orientations and relevant remappings for changed
input or drawing. Back up progress before testing cache regeneration.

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

## Serial Monitor Options

Use `python3 scripts/debugging_monitor.py` for enhanced logs or
`pio device monitor` / the IDE monitor. Device access and measurements remain
within the authorized task.

## Live Debugging Patterns

See `lib/Logging/Logging.h:69`. Use `LOG_DBG` for measurements, `LOG_LEVEL=2` for debug logging, and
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

Accept only a known timestamp field inside each run’s own save interval, inclusive after
rounding both endpoints down to whole seconds. Keep the raw difference and require every
other byte, name and screenshot to match.
See `test/ui_screens/compare.py:12`.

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
