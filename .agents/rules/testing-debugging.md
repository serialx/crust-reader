# Verification

### Testing and verification workflow

Documentation only — inspect the diff, resolve links and anchors, check
examples against source and run tests that read the changed files.
For host-only scripts, diagnostics or tests, also run the affected host
tests and exercise changed commands, including failure cases. If a change
can affect firmware or its build, run all the firmware checks below.

### Code quality

Start in a clean checkout of the revision under test. Use the
[toolchain setup](../../docs/contributing/rust.md#toolchain-and-offline-setup)
and CI dependencies, including QRCode and libc++
(`.github/workflows/ci.yml:26`, `.github/workflows/ci.yml:94`,
`.github/workflows/ci.yml:248`, `.github/workflows/ci.yml:287`,
`.github/workflows/ci.yml:301`).
Run from the repository root with clang-format 21 on PATH.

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

Manual CI dispatch uses `test/run_host_tests.sh full build/test`. Check
affected profiles as well as the shared C3 image. For the linked X3 audit
put the RISC-V toolchain on PATH as in the [audit guide](../../test/stack_routes/README.md).

```bash
set -euo pipefail
pio run -e default | tee pio.log
python3 .github/scripts/firmware-stats.py pio.log default "$(git rev-parse HEAD)" \
  .pio/build/default/firmware.bin "$(git rev-parse HEAD^)" > firmware-stats.json
python3 test/stack_routes/audit.py --elf .pio/build/default/firmware.elf --out build/stack-audit
```

Use the task parent in place of `HEAD^` for a multi-commit unit. Compare
with matching parent stats (`.github/workflows/ci.yml:190`, `.github/workflows/ci.yml:211`). Keep
generated reports out of commits. Check both stack reports, including inherited excesses. Never raise a ceiling.
Report [stack routes, image size and static RAM](hardware-resources.md)
against the parent. On affected screens report free heap, minimum free heap
and largest block against the parent and explain any loss. Measure internal
memory and PSRAM separately, including warm repeats and return to the
starting screen. Record board, settings, revisions, workload and inputs.

### Emulator and panel checks

Compare parent and candidate on X3 and X4, both polarities. Build
`pio run -e ui_oracle` in each worktree with identical version text and
the [local activity fixtures](../../test/ui_screens/README.md#local-activity-entry-fixtures).
Use the same emulator identity and fresh external output directories.
Replace the uppercase arguments with paths.

```sh
python3 test/ui_screens/matrix.py --build PARENT_BUILD --emulator-identity EMULATOR_JSON --out BEFORE
python3 test/ui_screens/matrix.py --build CANDIDATE_BUILD --emulator-identity EMULATOR_JSON --out AFTER
python3 test/ui_screens/compare.py BEFORE AFTER --json RESULT
```

For changed panel uploads, neither the emulator nor screenshots can judge
the physical result. Require transfer byte equality including commands,
order and chip-select boundaries except for documented decisions and
[corrected pictures](display.md). Compare refresh kinds and counts too.
Record traces by controller and schedule a visual check on each affected
controller. A pass on one never qualifies another. Report hardware as
pending until checked. Check ghosting, gray levels, borders and inversion.

### Devices and privacy

Hardware runs on the maintainer's schedule. Keep a checklist with expected
results and failure signs. Only one agent may use a device at a time.
Automated passes use no button presses or deep sleep unless the maintainer
agrees. Follow [privacy rules](../../AGENTS.md#start-here) for every log
and fixture. Use all orientations and relevant remappings for changed
input or drawing. Back up progress before testing cache regeneration.

### Compact build output

Preserve the exit status and save redacted output outside the repository.
Report the target, result and log location. Inspect the relevant failure
context. A failed setup leaves the build unchecked.

### Debugging Crashes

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

### CI/CD Pipeline Awareness

Inspect current matrices under `.github/workflows/` before claiming board
coverage. Preserve pinned core/packages and patches. Release/RC board-specific
asset naming must agree with OTA discovery. Fix existing CI failures affecting
the change before handoff.

### Serial Monitor Options

Use `python3 scripts/debugging_monitor.py` for enhanced logs or
`pio device monitor` / the IDE monitor. Device access and measurements remain
within the authorized task.

### Live Debugging Patterns

See `lib/Logging/Logging.h:69`. Use `LOG_DBG` for measurements, `LOG_LEVEL=2` for debug logging, and
`logSerial.flush()` when a crash may lose buffered output. Task stack diagnostics
use `uxTaskGetStackHighWaterMark()`; heap diagnostics follow `HalMemory`, not
a combined free-byte reading. The enhanced monitor plots PSRAM separately when
those log values are supplied.

## Comparisons and checks

These are manual comparisons. The cited harnesses supply observations and
cover specific workloads. They do not enforce every acceptance condition.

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
