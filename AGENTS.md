# Crust Reader agent guide

Crust is an experiment, not meant for stable, everyday use. AI coding agents
write all the code. There is no human code review. Read [scope](SCOPE.md)
and [known differences](docs/crust-differences.md) first.

Compatibility with the same-numbered CrossPoint release is a goal, not a
guarantee. Keep features, settings, file formats and SD layout compatible.
Change what people see or do only by decision. Never change what files and
programs see. Preserve protocol identifiers, paths and stored values, even
when names shown to readers differ. Never add an LCP release key.

## Start here

Run `uname -s`, `git branch --show-current`, `git remote -v`, `git status --short`
and `git submodule status`. Check the [SDK](freeink-sdk/docs/README.md) at
the pinned revision. Resolve a missing or different checkout before relying
on it. Inspect the selected board, relevant callers and existing behaviour.
Explain unexpected inherited changes. Cite source lines or tests for claims.
Use plain English for non-native readers.

Never print the environment or any variable that might hold a credential.
Never type or request a Wi-Fi password. Never copy private books, fonts
or dictionaries into the repository, logs or evidence. Use public fixtures.

## Integration

The coordinator writes one task card per unit with a parent, scope, expected
behaviour, budgets and checks. Workers implement and verify in separate
worktrees and commit on their own branches. Follow the [Git rules](.agents/rules/git-workflow.md).
Measured [checks](.agents/rules/testing-debugging.md#testing-and-verification-workflow)
decide integration. There are no independent review passes.

The coordinator stops and asks the maintainer only for a deliberate change
to what a person sees or does, new persistent state or a file-format change,
sleep, power or storage changes, a budget overrun, or a blocking finding
without a clean fix. When checks pass, the coordinator merges into `develop`
and sends a short digest with what changed, before and after numbers,
remaining issues and their owners. The maintainer can veto with `revert <task>`.
Hardware checks follow the maintainer's schedule and do not block the next unit.

## Find the relevant rules

Read only the sections needed for the decision. Use
[firmware handoff](.agents/skills/firmware-handoff/SKILL.md) for changes to
firmware or its build. Documentation and host-only work use the lighter checks.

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
