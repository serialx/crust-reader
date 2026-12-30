---
name: firmware-handoff
description: Check a change that can affect the firmware or its build against its parent, and report the results. Use before the final commit and hand-back of such a change.
---

# Hand back a change

1. **Diff.** Inspect the final diff against the parent. Account for every
   file, including generated inputs and dependency pins. Check that it
   stays inside the task and inside [scope](../../../SCOPE.md), and that no
   [stop-and-ask case](../../../AGENTS.md#rules-that-always-apply) was
   crossed without an answer.
2. **Checks.** Run the [unit tier](../../rules/testing-debugging.md#firmware-checks)
   on the final commit and no batch check. After later commits of test
   files or the counter lock alone the host lane needs only the
   [short rerun](../../rules/testing-debugging.md#short-rerun).
   The coordinator's preparation and integration
   workers run the batch tier once per integration step. They compare
   the stacked commits with the previous confirmed step. Without a
   coordinator, run both tiers against the task parent.
   For [firmware-identical builds](../../rules/testing-debugging.md#firmware-identical-builds),
   follow the proof and reporting rules for your tier.
   Changes to build scripts, partitions, translations,
   generated inputs and release automation count as firmware changes when
   they can affect the build or its output. Fix failures that belong to the
   change and repeat the affected checks. A failure you believe is
   inherited must be reproduced on the parent before you call it inherited.
3. **Numbers.** Build the parent the same way and give before and after:
   image size, static RAM, stack routes that changed, and heap numbers on
   the affected screens. Give a one-line reason for each increase.
   Recordings cover output only. Size, memory and speed
   [still need the parent](../../rules/testing-debugging.md#firmware-checks).
4. **Hardware list.** Write a short checklist for the maintainer: the
   steps, the expected result and what a failure looks like. Mark it as
   not yet run unless the task included a device pass.
5. **Report.** Commit, then hand back in the
   [form in the guide](../../../AGENTS.md#hand-back). Separate what ran
   from what did not. With a coordinator, the unit worker reports each
   batch check as “not run in this unit, run at the batch tier”.

The coordinator checks the report against the task card, merges firmware
changes only after the batch tier passes and sends the digest. There is
no independent review round and no approval step.
