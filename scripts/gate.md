# Run the firmware checks

Run [gate.py](gate.py) from the root of a clean checkout of the revision under
test. The [verification rules](../.agents/rules/testing-debugging.md#firmware-checks)
still decide what to run and how to judge differences. The driver records
measurements and preserves the existing tools' exit codes. It does not decide
whether to accept a size increase, an inherited finding or an intentional change.

## Attribute image size

Run [firmware_size.py](firmware_size.py) separately from the driver. Save
`firmware.elf`, `firmware.map` and `firmware.bin` together for each C3 build.
Keep the same stem for all three. Compare matching profiles and toolchains.
The RISC-V tools must be on PATH or in PlatformIO's usual package directory.
Use `--tool-prefix /path/to/riscv32-esp-elf-` to select another installation.

```sh
python3 scripts/firmware_size.py compare base/firmware.elf head/firmware.elf
python3 scripts/firmware_size.py compare base/firmware.elf head/firmware.elf --json > size.json
python3 scripts/firmware_size.py budget /tmp/crust/my-unit/release/firmware.bin
```

Report the source column for each unit. Report raw bytes and static RAM too.
CI checks the raw `gh_release` size and stack on Linux on each push.
Run `budget` locally at release qualification on the raw full image from
the [Mac release slot](#repeat-less-work) below. Exit 1 means
it exceeds the [flash budget](../.agents/rules/hardware-resources.md#flash-size).
Exit 2 signals an input or tool error. A smaller image does not lower the
[ceiling](../docs/decisions/05-budgets.md).

The meter partitions loadable ELF sections. It counts aliases once and
groups unnamed bytes by section and owner. For the same caller and target,
a change between a compressed jump, a direct jump and an AUIPC/JALR pair
counts as position. So do linker fill and the difference between the raw
image size and the sum of loaded sections. The rest counts as source.
The two columns sum to the image delta. Growers and shrinkers rank by
source bytes. JSON includes the full list, including equal-size content
changes. RAM includes `.dram0.data`, `.dram0.bss` and `.noinit`.

This is an estimate. Inlined code belongs to the caller. Compiler changes
to inlining, branch widths, constants and shared bodies can appear as
source. Names, map inputs and debug locations can be missing or ambiguous,
especially after LTO. Repeated calls to one target can pair differently.
Pointer relocations can flag unchanged modules with zero net cost.
Inspect the map and disassembly before attributing a surprising result.

## Prepare both checkouts

Use Python 3.11 or newer on macOS or Linux. Use the screen harness virtual
environment for the driver. Put PlatformIO, the pinned Rust tools, the RISC-V
tools, clang-format 21, CMake, Ninja, Node and the usual CI dependencies on
PATH. On macOS install Rust's llvm-tools for the toolchain selected in
`rust/`. Initialize the pinned SDK with `git submodule update --init --recursive`.

Follow the [emulator setup](../test/ui_screens/README.md#prerequisites-and-build)
once. Use the same emulator identity on both sides. The tracked `ui_oracle`
profile includes the [UI fixtures](../test/ui_screens/README.md#local-activity-entry-fixtures)
and update hooks. Check for overrides in `platformio.local.ini`.
Follow the [version and build rules](../.agents/rules/testing-debugging.md#build-size-and-stack).
Match the version text, tool versions, package paths and overrides. Absolute
framework paths can appear in the image. Only check builds
(`CRUST_CHECK_BUILD=1`) of `default` and `ui_oracle` are independent of the
checkout and package folders. A
warning from `git_branch.py` names a framework cache that must be rebuilt first. The driver preserves local configuration
and adds no firmware flags. When changing the C3 package path, start with a
fresh checkout with empty build and SCons caches. Old object paths can
otherwise coexist with new ones and fail the port gate. A cached Arduino
object can also retain an old path after a clean build.

Make a separate checkout of a parent or reference with a lock, so that no
cleanup deletes it while it is in use:

```sh
python3 scripts/reference_worktree.py add /tmp/crust/unit/parent "$parent" --reason 'unit, parent build'
python3 scripts/reference_worktree.py remove /tmp/crust/unit/parent
```

`remove` unlocks and deletes only checkouts made by `add`, and refuses one with
uncommitted files. Ignored files such as `.pio` are deleted. In a cleanup skip each
worktree that `git worktree list` shows as `locked`, and never force its removal.

The examples assume the virtual environment is active. Set these paths to your
local directories. Each output directory must be new and outside the checkout.

```sh
store=/tmp/crust/store
identity=/tmp/crust/base/emulator/emulator-identity.json
run=/tmp/crust/check-1
```

## Full candidate run

For unit and step runs follow [case selection](../.agents/rules/testing-debugging.md#case-selection).
Use [selected stages](#select-stages) or separate commands. Run supplements
and finer selections separately. Build `device_control` at every batch tier.
For comparison or serial-control changes and before release, also run
the [comparison build, port gate and stack audit](../.agents/rules/testing-debugging.md#comparison-image).
The full example below covers the driver stages only. Replace `HEAD^` with the
previous confirmed step. Without a coordinator, run both tiers against
the task parent. For [firmware-identical builds](../.agents/rules/testing-debugging.md#firmware-identical-builds),
select stages according to the proof for your tier.

```sh
CRUST_CHECK_BUILD=1 python3 scripts/gate.py --out "$run" --parent HEAD^ \
  --store "$store" --identity "$identity" -j 1
```

With `--store` the driver first takes the images of the parent from
[the store](#the-store) and fails if they are missing. The driver's default
order when invoked with all stages is
`format rust idiom host default ports analysis stack release_stack boards ui_oracle capture compare heap`.
Its host stage runs the Python and Node firmware report tests,
[the gate and store tests](../test/test_gate.py), separate UI discovery
(`test/ui_screens/test_*.py`, with Pillow) and the default CMake/CTest lane.
For routine checks follow the [check order](../.agents/rules/testing-debugging.md#code-quality).
Run the report pair at the join and in a unit changing either tool.
Keep the gate tests. Use the lane's UI discovery once when the inputs,
interpreter, prerequisites, counts and commit match.
The port check follows the verified link map of the current ELF
and uses the same `--ssd1677-resident` option as the
[default X4 build hook](check_rust_ports_build.py).
The ports stage also runs [the log guard](check_service_logs.py). Call the
EPUB service table through `log_on` and `log_line` in `app/epub/logging.rs`
so the build's log level applies to every call.
Omit `analysis` and `release_stack` from routine local stages. CI runs
cppcheck on each push to `develop`. Use `analysis` for changes to check
settings, suppressions or the tool version, or to reproduce a CI failure.
It runs [pio_check.py](pio_check.py) with `-j` cppcheck processes at a
time and a [result cache](#repeat-less-work).
Use `stack` for the unit's linked `default` route and sleep totals.
The `release_stack` stage builds `gh_release` and runs the
[release audit](../test/stack_routes/README.md#qualifying-the-shipped-x3-image).
To reuse that image, supply its ELF and adjacent map in the matching
checkout with the X3 translation header still in place.

```sh
python3 scripts/gate.py --out "$run" --stages release_stack --release-elf .pio/build/gh_release/firmware.elf
```

The driver builds all nine additional [CI boards](../.github/workflows/ci.yml)
by default. At the batch tier pass the [selected profiles](../.agents/rules/hardware-resources.md#flash-size)
explicitly with `--boards`. Omit the boards stage if only `default` is due.
The UI build regenerates the normal translations after the board builds. The full capture uses
[the matrix](../test/ui_screens/matrix.py) on X3 in both polarities.
`--machines x3 x4` adds X4 to the captures, the comparison and the heap pairs.
`-j` limits jobs per command, including Cargo, CMake, CTest and the emulator
(one shard for each machine and polarity). The host wrapper further limits Cargo to one job.

Read `summary.json` for the selected stages, argv, working directories, job
limits, exit codes, elapsed seconds and output paths. Each stage also has a
JSON record and command logs under `--out`. A missing program or prerequisite
leaves the check `not_run`. A nonzero command fails the stage. Both stop the
run with nonzero status. Preserve the logs and repeat failed checks in a fresh
directory. Inspect the original static analysis and stack reports on both sides,
including inherited excesses. Follow the rules for repeat captures when cases
differ. There are no automatic retries. The comparison always runs: the
store only saves the emulator run of a case that was captured before.

The heap gate requires both sides of every planned case, mark and occurrence
to have readings for the same memory banks. A missing, extra, out-of-order,
incomplete or corrupt mark fails the check. The error names the case, mark,
occurrence and side. The only exception is a case with no planned or recorded
heap marks and `"no_heap_marks": true` in both manifests. Without explicit
`heap:` steps, the gate uses the last periodic reading per bank during each
screen interval while the expected activity was current. A short interval
without a sample fails and needs a synchronized heap mark. In `heap-pairs.json`,
the first occurrence keeps its `case/mark` key. Later occurrences append
` #2`, ` #3` and so on. The gate records changes in free bytes, minimum free
bytes and largest block size as evidence. The batch tier judges network marks.

## Measure the cost of checks

Each gate run prints the stages in descending CPU time and saves that table
in `summary.json` under `cost.stages`. The total wall time sums the timed
stages, including waits inside a stage. Each command that started has
`seconds` (wall), `user_seconds`, `sys_seconds`, `cpu_seconds` (user plus
system) and `peak_rss_bytes`. On macOS and Linux, `wait4` includes the CPU
of descendants the command waited for. Detached jobs are outside the
measurement. Stage CPU sums command CPU and excludes the Python driver’s
own work. Peak RSS is the largest resident set reported for a process,
so concurrent processes can use more memory together. Failed runs keep
their partial measurements. A missing executable has no resource sample.

The command records and the stage totals also give `ccache_hits` and
`ccache_misses`. A direct miss followed by a preprocessed hit counts as one
hit. A command without cacheable calls contributes zero. The meter sets a
temporary `CCACHE_STATSLOG` unless you set one. With your own file it counts
only appended results, so use a separate path for concurrent runs.
Hand-run commands print their wall time, CPU and cache counts to stderr.

Use [cost.py](cost.py) to compare run directories or their summary files.
Compare like stages, jobs, cache states and machines. Positive differences
mean that the second run cost more. Record a completed run once to append
one JSON line with its revision, result, costs and default image bytes
(`null` if unmeasured). Runs predating the meter have no CPU data.

```sh
python3 scripts/cost.py compare "$previous" "$run"
python3 scripts/cost.py --log /tmp/crust/step-cost.jsonl record "$run"
python3 scripts/cost.py --log /tmp/crust/unit-times.jsonl -- git diff --check
```

For hand-run commands, the form with `--` passes through stdout, stderr
and exit status. It appends one line per invocation, including the argument
list and exit status. Use commands without secrets or private paths. The
default log is `cost.jsonl` in the current directory. Use an external
`--log` to keep the worktree clean. Append operations take a file lock.

## The store

[gate_store.py](gate_store.py) keeps parent images, their reports and single
screen captures, so that units with the same parent do not repeat them. Use one
directory for all workers of a machine, outside the repository, and
[copy new entries](#several-machines) between the machines.

Look up the parent image by commit first, then its captures by image hash. One
commit can give different image bytes: an ordinary `ui_oracle` build contains
local paths. Build it with `CRUST_CHECK_BUILD=1`, which gives the same bytes in
each folder. Images of older steps are ordinary builds, so all workers use the
stored image of a commit, not their own build of it.

```sh
python3 scripts/gate_store.py get-image --store "$store" --profile ui_oracle \
  --commit "$parent" --out /tmp/crust/unit/parent-ui
for side in parent candidate; do
  python3 scripts/gate_store.py capture --store "$store" --build "$side-build" \
    --emulator-identity "$identity" --out "$side" --jobs 3 --groups files display
done
python3 test/ui_screens/compare.py parent candidate --groups files display
```

`capture` takes the selection options of
[capture.py](../test/ui_screens/README.md#capture-and-compare) with the same X3
default, or exact names of either machine with `--cases`. It copies the cases that the store has, runs `capture.py` for the
others, stores these and writes the same manifest and directories. Each run has a
`source`: `store` or `capture`. The caller takes the emulator slots.

| Command | Purpose |
| --- | --- |
| `put-image --profile P --build DIR [--report PATH ...]` | Store the build of a clean `HEAD` with its audit and gate reports. The first image of a commit stays. |
| `get-image --profile P --commit REV --out DIR` | Copy the image and its reports. Exit 1 if there is none. |
| `capture` | See above. |
| `prune --days N` | Delete entries that nobody used for N days. |
| `sync --from [HOST:]DIR`, `sync --to [HOST:]DIR` | Copy missing entries from or to another store. |
| `export --commit REV ... --out FILE` | Write the images of these commits and all captures of them to one archive. |
| `import FILE` | Add the entries of an archive. |

The key of an image is its commit, profile, `platformio.local.ini`, host type
and whether it is a check build. For `ui_oracle` the driver and `get-image` prefer
the check build and otherwise take the ordinary one. `default` images must be [check builds](../.agents/rules/testing-debugging.md#build-size-and-stack).
Set `CRUST_CHECK_BUILD=1` for both `put-image` and `get-image`.

The key of a capture is:

- the SHA-256 of `firmware.bin`, `firmware.elf`, `partitions.bin` and `bootloader.bin`;
- the case name and its full contract (settings, fixture bytes, card paths, steps, pacing, fault and screens);
- the emulator identity without its paths and without the hash of the wire
  plugin. The files it names are hashed again on each use. No capture loads that
  plugin, and each machine compiles its own copy;
- the hash and version of the file that `--gdb` names, also when it is a wrapper;
- the host type, for example `Darwin-arm64`;
- `capture.py`, all modules it imports and all repository files that this code names, for example `screens.json`.

The standalone fault tools load the wire plugin and write their own reports.
They import screenshot helpers from `capture.py`. The capture harness never
imports those tools. The host stage checks that it stays free of plugin options.

A changed key part is a miss. An entry appears with one rename, and a reader
checks every file of its copy. A partial, changed or deleted entry is a miss, so
you can delete the store or a part of it at any time. If the store cannot be
written, the capture still succeeds and prints `Not stored`.

**What is not stored.** Groups that open the Wi-Fi selection, network mode or
web server screen, all groups with network names that have no proof, and each
capture whose log shows one of these screens. In step 38 eleven such groups gave
different heap values for the same image. The other network groups in the store
gave equal wire bytes, pixels, refreshes, heap marks and card files in at least
three runs of each of two images. Supplement scripts do not use the store.

**Repeats.** A stored capture is one reading. When a rule asks for a repeat or
for several readings of a build, use `--fresh`, which never reads the store.
By default `capture` also runs 2 % of the stored cases again (at least one)
and fails if a repeat differs. Change the part with `--recheck`. The manifest
records the cases and the `--seed` that chose them. On a difference keep the
entry, repeat the case with `--fresh`, and find the cause before you delete it.

Card images contain the date of their capture. Do not compare raw files of a
stored card with those of a new one.

### Several machines

A stored capture is valid on another machine with the same key. Copy both ways
after each publication and before a large comparison:

```sh
python3 scripts/gate_store.py sync --store "$store" --from HOST:/tmp/crust/store
python3 scripts/gate_store.py sync --store "$store" --to HOST:/tmp/crust/store
```

`HOST` is an `ssh` destination that needs no password and has Python 3.11 or
newer as `python3` or in `/opt/homebrew/bin`. The command sends its own code, so
the other machine needs no checkout. A plain directory also works. For a machine
that starts empty, move one parent as a file:

```sh
python3 scripts/gate_store.py export --store "$store" --commit "$parent" --out parent.tar.gz
python3 scripts/gate_store.py import --store "$store" parent.tar.gz
```

A copy never deletes or replaces an entry. The receiver checks the key and every
file before the entry appears, so workers can use both stores meanwhile. When
both stores have a key, the artifact hashes of an image, or the settings, pixels
and refreshes of a capture must be equal. If not, both entries stay, the command
names them and exits 1. Find the cause before you delete one. It also exits 1 when
an entry was damaged or deleted during the copy. The other entries are copied.
Run it again. `prune` works on one store, and a later copy brings an entry back
that another store still has. Prune all stores.

Card images are sparse files of 2 GB. The copy uses `tar`, which skips the holes.
Do not copy a store with plain `rsync` or `scp`.

The keys match only if the machines use the same eink-qemu release and the same
`--gdb` file, byte for byte. A wrapper must therefore not name a local Python.
macOS and Linux entries never match, because the host type and the emulator
programs differ. Share captures of Linux machines among Linux machines.

### Publish

After a qualified run, store its images for the next units:

```sh
python3 scripts/gate.py --publish "$run" --store "$store" --out /tmp/crust/publish-1
```

This needs a passed run of the clean `HEAD`. It stores the `default` image with
size, audit, analysis and port reports if the run has the stages `default` and
`stack`, and the `ui_oracle` image if it has that stage. The captures are
already in the store. For a first parent run the same stages with `--parent HEAD`
and without `--store`, then publish.

## Select stages

```sh
python3 scripts/gate.py --out /tmp/crust/check-host --stages rust host -j 3
python3 scripts/gate.py --out /tmp/crust/check-boards --stages boards --boards sticky x4pro
CRUST_CHECK_BUILD=1 python3 scripts/gate.py --out /tmp/crust/check-ui --parent HEAD^ \
  --store "$store" --identity "$identity" --stages default ui_oracle capture compare heap --groups general
```

Selections keep the standard order and cover only those inputs. Supply
`--source` with a previous run directory for capture from its frozen build or
comparison and heap extraction from its capture. Standalone heap extraction
also runs the comparator to check compatibility. Use matching default objects
for standalone ports, analysis and stack stages. Compare and heap need `--store`
and the parent's `ui_oracle` image in it. Default and stack need the parent's
`default` image. Missing parent captures are made from the stored image. Without `--store`, standalone build stages only measure the
checkout under test. Use `python3 -m unittest discover -s test -p test_gate.py`
to exercise the driver without a device.

## Rust idioms

Run the unit stage with `python3 scripts/gate.py --stages idiom -j 3 --out /tmp/crust/check-idiom`.
It saves the C3 library diagnostics in `clippy.jsonl` and checks
[idiom.lock](idiom.lock) version 2. Each tree has separate production and
fixture counts. Only production has per-file, dependency and Clippy budgets.
A lint cannot borrow another lint's decrease. Fixture increases are reported
separately. Fixtures that use unsafe code or export C names need a source
reason, subject to the shrinking list of existing exceptions. See
[the Rust guide](../docs/contributing/rust.md) for scope selection, reason
lines and lock updates.

A compiler failure, incomplete diagnostic stream, unclassified Rust source,
rule violation or stale lock stops the stage. In `idiom-counts.json` read
`before.production.total` and `after.production.total` for each unit. The coordinator
[judges the counters once per step](../docs/decisions/05-budgets.md).
The shorter `before.total` and `after.total` refer to the same numbers.
Use `after.fixtures.total`, `fixture_changes` and `after.grandfathered_count`
to see fixture costs, signed changes and remaining exceptions. A source
comparison reads each revision's build inputs even when its lock is old.

For a branch without a lock, use
`python3 scripts/idiom_ratchet.py compare BASE HEAD` from a checkout with
the tool. This reads both Git trees without switching branches. Add
`--json` for the same report format as the gate. To include Clippy, save
the same Cargo command's output with `--message-format=json` before
the final `--` in both checkouts and pass `--base-clippy BASE.jsonl
--clippy HEAD.jsonl`. The source-only comparison needs neither Cargo nor a
lock. Run `python3 -m unittest discover -s test -p 'test_idiom*.py'` to
exercise the counter and sweep failure cases.

## Repeat less work

These tools give the same results as the plain commands.

**Static analysis.** `python3 scripts/pio_check.py` takes the options of
`pio check` plus `--jobs N`, `--cache DIR` and `--no-cache`. PlatformIO still
selects the sources and flags and decides the result. The cache
(`~/.cache/crust/cppcheck`) is shared by all checkouts and holds only results
without a finding, so a source with a finding is analysed on every run.

**Firmware builds.** With [ccache](https://ccache.dev) on PATH,
[compiler_cache.py](compiler_cache.py) compiles the C and C++ firmware sources
through it. `CRUST_CCACHE` names another binary, or switches it off with 0.
[Check builds](../.agents/rules/testing-debugging.md#build-size-and-stack)
of `default` and `ui_oracle` map checkout paths so each profile can reuse its
own objects across worktrees. Debug data still names `.pio/libdeps/<profile>`.
For an incremental build, an edit that changes no used translation key and no
Rust source does not build the Rust library again.

**Release measurements on a Mac.** Build and audit the release slot at
release qualification and when a device session needs that image.
Run [release_slot.py](release_slot.py)
from your clean worktree with its pinned SDK and the usual installed C3
packages. Use Python 3.11 or newer and a new output directory outside the
worktrees. Pass a commit ID to measure a specific tip. To measure HEAD, run

```sh
python3 scripts/release_slot.py HEAD --out /tmp/crust/my-unit/release
(cd /tmp/crust/my-unit/release && shasum -a 256 -c SHA256SUMS)
```

The helper defaults to `~/.platformio`. On a host with a dedicated C3 core,
set `CRUST_RELEASE_CORE` to its absolute physical directory. The helper takes
the adjacent `.lock` file first, then `/tmp/crust/heavy.lock1`. Keep using
the same core for that checkout. Compare the BIN and allocated ELF sections
with the reference host before accepting results from a different core path.
Run the helper without another lock. It creates a detached Git worktree at
`~/orca/workspaces/crust-reader/release-slot` on first use. Reserve this path
for the helper. Leave its SDK, generated files and Git metadata alone. The
slot rejects edits, local overrides, stale inputs and package drift. It uses
the installed C3 framework and ccache, fresh profile outputs and a fresh SCons
cache. Each run records the exact commit, core path, package versions and
fingerprint, Rust version, sizes, hashes, time and cache counts in
`MANIFEST.json` after checking the ELF, map and BIN.
Only a completed manifest identifies a usable result. See `build.log`,
`cost.jsonl` and `ccache.stats` in the same directory for diagnostics.

Judge local `gh_release` size and static RAM with the BIN, ELF and map
from the same slot for both revisions. This profile keeps ordinary release flags,
clock and debug paths even with `CRUST_CHECK_BUILD=1`. Moving the build changes
the whole-ELF hash embedded in the BIN and can change its checksum and seal.
A matching size across paths does not prove identical firmware.

Once per integration step prove that caching preserves the `default` image.
Run this from the checkout of the step tip, with `pio` on PATH:

```sh
python3 scripts/check_cached_build.py -j 6
```

It builds `default` as usual with `CRUST_CHECK_BUILD=1`, then again from an
empty build directory without any cache, and compares the BIN and ELF. Exit 1
means that they differ. It then leaves both builds in `.pio` for inspection.

## Share a machine

Each checkout admits one driver at a time because builds write generated headers.
C3 uses the installed PlatformIO core and normal `.pio/build`. Static analysis
uses `.pio/check` so its automatic cleanup leaves the linked ELF intact. Keep that core
for C3. Board builds use three separate cores under `~/.platformio/crust-gate`
(or `--cores`), one each for sticky, onepage and prebuilt S3. Use the same root
across workers. PlatformIO installs pinned dependencies on first use. Keep the
cores warm. [The uv constraint](gate-pio.txt) keeps a new internal Python
environment on the CI Core version. Without it, a nested Arduino build can
replace SCons while the outer build still uses it. For an existing incompatible
environment, start with an empty board core or align its pioarduino version
with the CI pin before retrying. The [core directory](https://docs.platformio.org/en/latest/projectconf/sections/platformio/options/directory/core_dir.html)
also contains pioarduino's tool installation area outside the
[packages directory](https://docs.platformio.org/en/latest/projectconf/sections/platformio/options/directory/packages_dir.html).
A file lock protects each core during use. Other profiles get separate
[build directories](https://docs.platformio.org/en/latest/projectconf/sections/platformio/options/directory/build_dir.html)
under `--board-dir` (default `OUT/boards`). Use one build root per checkout.
Manual builds do not participate in these locks.

Capture uses a private read-only snapshot. Follow the machine's
[emulator slot rules](../.agents/rules/testing-debugging.md#emulator-comparison).
The driver uses the files `/tmp/crust/emulator.slot1` to
`/tmp/crust/emulator.slotN`. N is two thirds of the machine's cores, rounded
down and at least one (8 on 12 cores). Use `--slots PATH [PATH ...]` for
another pool. The driver takes only one exclusive non-blocking `flock` per
capture, even for a full matrix. Use `-j 1` on a shared machine, so that the
matrix runs one emulator in that slot. Do not hold extra slots while the
driver waits for its own.
The driver creates missing lock files, leaves them in place and retries
every minute while all slots are held. It releases its lock when capture
finishes and never removes another run's lock.
