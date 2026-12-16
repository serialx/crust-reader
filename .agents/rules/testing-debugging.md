# Verification

There is no human code review. These checks are the gate. Run them on the
final commit and compare with the parent revision of the task. Report a
check that could not run as not run, with the reason.

## Testing and verification workflow

| Change | Checks |
| --- | --- |
| Documents only | Inspect the diff, resolve links and anchors, check examples against the source, run the tests that read the changed files (`node --test test/firmware_comment.test.js` reads `README.md`) |
| Host-only scripts, tests or diagnostics | The above, the affected host tests, and the changed commands including a failure case |
| Anything that can affect the firmware or its build | All [firmware checks](#firmware-checks) |

## Firmware checks

1. Formatting and static analysis
2. Rust tests and host tests
3. `default` build, with image size and static RAM against the parent
4. Stack audit, with no ceiling raised
5. Emulator comparison against the parent on X3 and X4
6. Heap numbers on the affected screens against the parent
7. Affected board profiles other than the shared C3 image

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
pio check --fail-on-defect low --fail-on-defect medium --fail-on-defect high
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

Run `pio check` directly after a `default` build of the same revision.
Its result depends on the state of the shared framework packages. If it
reports findings in files you did not change, repeat it on the parent in
the same state before you call them inherited or new. Outside CI's Linux
image the command can fail on the unchanged code as well. The gate is then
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
python3 test/stack_routes/audit.py --elf .pio/build/default/firmware.elf --out build/stack-audit
```

Use the task parent in place of `HEAD^` for a unit with several commits.
Build the parent the same way and compare the two results. Build the two
`default` images one after the other. Profiles with `custom_sdkconfig`
rebuild framework packages that all checkouts on a machine share, and such
a rebuild can change the image by several kilobytes. If any other profile
was built between the two, build both again before comparing sizes. The
development version text contains the branch and the commit
(`scripts/git_branch.py:101`), so two revisions never give the same bytes
by default. For the comparison give both builds the same text: put the
same `-DCROSSPOINT_VERSION=` value in the build flags of both sides
through `platformio.local.ini`, or build the candidate from the uncommitted
tree on top of the parent commit. With equal text, a change that should
not alter the code gives an image that differs from the parent's only in
the ELF hash, the build time and the checksums
(`.github/workflows/ci.yml:190`, `.github/workflows/ci.yml:211`). Keep
generated reports out of commits. Read both stack reports, including the
inherited excesses, and never raise a ceiling. Report
[stack routes, image size and static RAM](hardware-resources.md) against
the parent, with a one-line reason for each increase. Also build each other
board profile the change can affect; a change in `lib/` or `src/` that is
not behind a board flag affects every profile in the CI matrix
(`.github/workflows/ci.yml:103`). For these a successful build of the
candidate is enough.

### Heap

On the affected screens report free heap, minimum free heap and largest
block against the parent and explain any loss. There is no fixed threshold.
Measure internal memory and PSRAM separately, including a warm repeat and
the return to the starting screen. Record board, settings, revisions,
workload and inputs. These numbers come from the emulator run or from a
device pass; without either, report them as not measured.

### Emulator comparison

The comparison needs the eink-qemu emulator named in the
[screen oracle guide](../../test/ui_screens/README.md#prerequisites-and-build)
and its identity file. They are not part of this repository. If you do not
have them, ask the coordinator or the person who gave you the task for the
path of the identity file. If there is none, report the comparison as not
run.

Run the matrix while no other heavy job runs on the machine. A full run
takes about half an hour with four sessions.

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
result. Repeat that case on a quiet machine with three parent captures and
one candidate capture, as described under
[comparisons and checks](#comparisons-and-checks). Report the first result,
the repeats, and whether the parent varies against itself. For a change that alters a screen on purpose,
list each differing state and show that nothing else differs.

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
