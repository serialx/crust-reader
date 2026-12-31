# Crust Reader agent guide

Crust Reader is a fork of CrossPoint Reader, an e-reader firmware for the
ESP32-C3 Xteink X3 and X4 and some other boards. It is an experiment: a
step-by-step rewrite in Rust. It is not meant for stable, everyday use.
[The goal](docs/decisions/01-objective.md) is the same firmware for users,
with the application built as a Rust library that runs on the device and Mac.
AI coding agents write all the code. There is no human code review, so the
measured checks below are the only gate. Do not skip one silently.

## Rules that always apply

1. **Compatibility goal.** Keep features, settings, file formats and SD
   layout the same as the CrossPoint release with the same number. It is a
   goal, not a guarantee. Never change what files and programs see: paths
   such as `/.crosspoint/`, stored values, cache versions and protocol
   identifiers. Names shown to a person may differ. See [scope](SCOPE.md)
   and [known differences](docs/crust-differences.md).
2. **Stop and ask** before any of these. Ask the coordinator if you have
   one, otherwise the person who gave you the task:
   - a deliberate change to what a person sees or does;
   - new persistent state or a file-format change;
   - a change to sleep, power or storage behaviour;
   - a change to what the panel receives on a C3 board (commands, bytes,
     order, refresh kinds or counts), see [display](.agents/rules/display.md);
   - a budget in the task that cannot be met;
   - a blocking finding without a clean fix.
   Do not ask for approval of finished work that is inside the task.
3. **Git.** Work on the branch of the worktree you were given; create a
   branch only when you start on `develop`. Never push, never open or close a pull
   request, never merge or rebase `develop`, unless the maintainer told you
   to in this task. No co-author or generated-by trailers. No bare
   `git stash`. See [Git rules](.agents/rules/git-workflow.md).
4. **Secrets and private files.** Never print the environment or a variable
   that may hold a credential. Never type or ask for a Wi-Fi password.
   Never copy private books, fonts or dictionaries into the repository,
   logs or reports. Use the public fixtures under `test/`.
5. **Devices.** Do not flash a device or open a serial port unless the task
   says so. Only one agent uses a device at a time. No button presses and
   no deep sleep in an automated pass unless the maintainer agreed.
6. **Upstream.** Never open an issue or pull request on CrossPoint. Never
   add an LCP release key.
7. **These documents.** Do not edit `AGENTS.md`, `.agents/`, `SCOPE.md`
   or `GOVERNANCE.md` unless the task is about them. If a rule is wrong,
   unclear or cannot be followed, say so under open items in the hand-back.
8. **Claims.** Give a source line or a test for each claim. Report what you
   ran with its result, and name each check you did not run and why.
   Write plain English for non-native readers.

## How work moves

- The **maintainer** sets scope, decides the stop-and-ask cases and
  controls publication. The maintainer can undo any unit with
  `revert <task>`.
- A **coordinator** agent writes one task card per unit: parent revision,
  scope, expected behaviour, budgets and checks. It starts workers, checks
  each hand-back against the card, merges passing work into `develop`,
  [pushes each confirmed step](.agents/rules/git-workflow.md#coordinator) and
  sends the maintainer a digest. It does not wait for approval.
- A **worker** agent implements one unit in its own worktree and branch,
  runs the checks and hands back. It does not merge.

If you received a task card, you are a worker. If a person gave you a task
directly and no coordinator is involved, act as a worker and hand back to
that person; merge only if they ask. There are no independent review
passes. Hardware checks follow the maintainer's schedule and do not block
the next unit.

## Start

Run `uname -s`, `git branch --show-current`, `git remote -v`,
`git status --short` and `git submodule status`. Create your branch from
the parent named in the task, or from `develop`. Record the parent
revision. Compare each unit with its parent and each integration step
with the previous confirmed step. The [SDK](freeink-sdk/docs/README.md)
must be at the pinned revision. Explain unexpected changes you find in the
tree; do not remove them.

Then read only the rule sections that match your change (table below),
inspect the code and its callers, and state how the change will be checked
before you edit.

## Checks before hand-back

**During the redesign.** Every unit reports image size and border counters.
The coordinator [judges them once per integration step](docs/decisions/05-budgets.md).
For each screen family it touches, a unit runs all proven rows against
[reference recordings](docs/decisions/04-recordings.md) on the Mac.
[Rows proven on the Mac](.agents/rules/testing-debugging.md#rows-proven-on-the-mac)
says which rows count and what stays on the emulator.
A recording is evidence for output only. Size, memory and speed
[still need the parent](.agents/rules/testing-debugging.md#firmware-checks).

Pick the row that matches the files you changed. Commands are in
[verification](.agents/rules/testing-debugging.md).

| Change | Required checks |
| --- | --- |
| Documents only | Links and anchors resolve; examples match the source; tests that read the changed files |
| Host-only scripts, tests or diagnostics | The above, plus the affected host tests and the changed commands, including a failure case |
| Anything that can change the firmware or its build (C, C++, Rust, build flags, partitions, generated inputs, translations, release scripts) | Both tiers of [firmware checks](.agents/rules/testing-debugging.md#firmware-checks) before merge to `develop` |

At either tier, skip emulator and heap checks only with one of the two
[proofs for firmware-identical builds](.agents/rules/testing-debugging.md#firmware-identical-builds).

**Unit tier.** On the final commit of every firmware unit run formatting,
Rust workspace tests, the [host tests its change reaches](.agents/rules/testing-debugging.md#host-tests-of-a-unit),
the `default` build with image size and
static RAM against the parent, the port gate and the stack audit. For a
change specific to one board family, also build one profile of that family.
Run [the unit's own cases](.agents/rules/testing-debugging.md#case-selection)
against the parent on X3, with paired heap on each. Use the task card,
[coverage map](test/ui_screens/coverage.json) and caller review.
The join runs the whole default host lane after merging every unit,
including host tools and documents. After a later merge rerun the join
checks on the new last commit. Only emulator and heap checks may be
skipped, with the [proof for firmware-identical builds](.agents/rules/testing-debugging.md#firmware-identical-builds).
The batch tier runs the step plan on the joined image. Repeat the whole
lane at the batch tier only if the commit changed.
Record what was deferred and why.
The unit tier ends here. A unit with a coordinator does not build
device_control or the comparison profile and does not run their gates.
A unit that changes serial control or comparison code runs
[`cargo check` with that feature set](.agents/rules/testing-debugging.md#feature-checks)
instead. For a Rust source change run all eight [board feature checks](.agents/rules/testing-debugging.md#feature-checks).
On earlier commits test the changed Rust packages, their consumers and fixtures.
The task card names the unit checks and no batch check.

**Join.** A join puts several finished units on one branch. Before the host
lane, pass the strict idiom lock check, formatting and the link and anchor
checks for changed documents. [Check the test map](.agents/rules/testing-debugging.md#code-quality)
right after configuring. Run the builds, Rust workspace tests, firmware
report tests, whole default host lane, stack audit and port gate.
The join merges each unit with a merge commit of its own and runs the ratchet
step check from the previous confirmed step. The tool judges each merge alone.
It runs the emulator comparison only for the screen groups that two
or more of its units touch, plus anything a conflict resolution changed. It
does not repeat the cases each unit already ran. Start the batch tier on
the join commit at once. The accepted cost: a fault from the combination
shows at the batch tier and may need a bisect.

In the unit tier and in a join, [network heap marks](.agents/rules/testing-debugging.md#network-heap-comparisons)
are recorded and reported but do not stop or fail the unit. The batch tier
judges them.

**Batch tier.** The coordinator's preparation and integration workers run
this tier once per integration step on the stacked commits. Run the unit
checks, [selected boards](.agents/rules/hardware-resources.md#flash-size),
`device_control` and the [step cases](.agents/rules/testing-debugging.md#case-selection)
with paired heap. Run `python3 scripts/check_cached_build.py` once per step.
For comparison or serial-control changes and before release, also build
the [comparison image](.agents/rules/testing-debugging.md#comparison-image)
and run its port gate and stack audit. On each push to `develop`, CI
builds all ten profiles, runs cppcheck and checks the Linux release
image against its size and stack limits. Repair failures
before confirming the next step. Keep the scheduled hardware spot checks.
Run [mutation tests](.agents/rules/testing-debugging.md#code-quality)
whose owner or sensitivity harness changed since the previous confirmed
step, plus any with unknown owners. Run the whole lane once before each
release or RC.
Compare with the previous confirmed step. Run the guards, core set, lane
set, all paired cases, the batch card's wanted cases and recorded witnesses.
For each changed function that no case executes, add a case or name the
function, reason and host test in the hand-back. A step covers about a
third of the X3 inventory. Before each release or RC run the full matrix
(`--full REASON`) against the previous qualified release.
For an unwanted screen difference the coordinator runs the differing cases
on each unit's last commit to find the unit that must repair it. Bisect
other differences to find the unit and hold or repair it. Confirm the step only when the batch tier passes.
A differing row in an [accepted class](.agents/rules/testing-debugging.md#accepted-classes-at-the-batch-tier)
passes with its proof.

With a coordinator, the unit worker reports each batch check as
“not run in this unit, run at the batch tier”. If a person gives you a
task directly without a coordinator, run both tiers against the task
parent. Nobody else will run the batch tier.
You then also judge the counters and the image size of your change against
the task parent and report them to that person. When a host row or a
recording differs, reproduce the difference with a parent pair on the
emulator before you attribute it.

Rust tests and host tests may run while a PlatformIO build runs or waits.
Run emulator comparisons in parallel, including real loopback
transfers, web and live OPDS. Follow the machine's [slot rules](.agents/rules/testing-debugging.md#emulator-comparison)
for capacity. Hold at most four emulator slots on a shared machine and
never hold one while you wait for another. Follow the [repeat rule](.agents/rules/testing-debugging.md#repeat-captures)
before attributing a difference to a commit. Report whether it repeated
and whether the parent varies.

Follow the rules for [VM evidence and waits](.agents/rules/testing-debugging.md#vm-evidence-and-waits).

Report a check that cannot run on your machine (for example, no emulator)
as not run.
It is never reported as passed, and it is not replaced by reasoning.
For firmware changes follow
[hand back a change](.agents/skills/firmware-handoff/SKILL.md).

## Hand-back

Commit, then report in this form:

- **What changed:** two or three sentences, with the branch, commit and parent.
- **Checks:** each check with its command and result; each check not run, with the reason.
- **Numbers:** before and after for image size, static RAM, and any stack, heap or timing value the change can move. Give the reason for each increase.
- **Open items:** inherited defects found, problems seen outside the task (report them, do not fix them), hardware steps still to do with the expected result, anything the next unit must know.

The coordinator's digest to the maintainer has the same four parts, in
short form, and ends with the veto line `revert <task>`.
Report image growth for a step in two lines, each with its reason. Give
temporary growth (code that exists twice while a family moves) and lasting
growth separately ([decision 5](docs/decisions/05-budgets.md)).

## Find the relevant rules

| Decision being changed | Relevant guidance |
| --- | --- |
| Routine builds or host setup | [existing environment](.agents/rules/environment.md#build-in-an-existing-environment) |
| Personal build flags or ports | [local overrides](.agents/rules/environment.md#platformiolocalini-personal-overrides) |
| Allocation size/failure, buffer or cache lifetime, hot-path containers, or hardware limits | [hardware-resources.md](.agents/rules/hardware-resources.md); use `heap-discipline` for allocation decisions |
| Optional features in shared code, new struct fields or template code, device-specific code, or SDK bumps | [flash size](.agents/rules/hardware-resources.md#flash-size) |
| Hardware/storage access, rendering contracts, input ownership, or SDK boundaries | [HAL contracts](.agents/rules/architecture-hal.md#hardware-abstraction-layer-hal) and relevant sections of `hal-and-abstractions` |
| Build flags, dependencies, or board profiles | [build environment and flags](.agents/rules/architecture-hal.md#build-environment) |
| C or C++ implementation | [coding conventions](.agents/rules/coding-standards.md#naming-conventions); consult the relevant pitfall/allocation section and use `control-flow-clarity` for state modeling |
| Lists, controls, touch routing, or layout | [shared UI](.agents/rules/ui-activities.md#shared-ui-and-input) and [orientation](.agents/rules/ui-activities.md#orientation-aware-logic) |
| Input edges or activity/popup transitions | [input ownership](.agents/rules/ui-activities.md#input-frames-and-ownership) and its transition/verification sections |
| Activity resources or worker tasks | [activity lifecycle](.agents/rules/ui-activities.md#activity-lifecycle-and-memory-management) and [workers](.agents/rules/ui-activities.md#freertos-task-guidelines) |
| Runtime font discovery, rendering, or cache lifetime | [font ownership](.agents/rules/ui-activities.md#runtime-fonts-and-cache-ownership) |
| Plugin, service, web endpoint, or protected-book contracts | [service contracts](.agents/rules/architecture-hal.md#service-and-plugin-contracts) and the linked contract that applies |
| Builds, formatting, or verification | [testing workflow](.agents/rules/testing-debugging.md#testing-and-verification-workflow) and [compact build output](.agents/rules/testing-debugging.md#compact-build-output) |
| Crashes, CI, or serial measurements | [crash diagnosis](.agents/rules/testing-debugging.md#debugging-crashes) or the matching CI/serial section |
| Branch creation, merges, commits, or publication | [git-workflow.md](.agents/rules/git-workflow.md) |
| User-facing strings or language metadata | [translation workflow](.agents/rules/generated-files-cache.md#translation-workflow) |
| Generated HTML/i18n or font assets | [generated sources](.agents/rules/generated-files-cache.md#files-generated-by-build-scripts) or [font generation](.agents/rules/generated-files-cache.md#font-generation) |
| Cache formats, layout persistence, or invalidation | [versioning](.agents/rules/generated-files-cache.md#cache-file-format-versioning) and [invalidation](.agents/rules/generated-files-cache.md#cache-invalidation-rules) |
| Rust ownership, ABI or callbacks | [Rust boundaries](.agents/rules/architecture-hal.md#ownership-and-language-boundaries) |
| Panel transfers, replay or screenshots | [display contracts](.agents/rules/display.md) |
| Power, network or storage changes | [device contracts](.agents/rules/device.md) |
| Scope or structural changes | [scope](.agents/skills/scope-discipline/SKILL.md) and [refactoring](.agents/skills/refactor-for-review/SKILL.md) |
