---
name: firmware-handoff
description: Check a change against its parent and report the results for integration.
---

# Hand back a change

1. Inspect the final diff against the named parent. Account for every file,
   including generated inputs and dependency pins. Check scope and the
   affected topic rules from the [guide](../../../AGENTS.md).
2. Run the [applicable checks](../../rules/testing-debugging.md#testing-and-verification-workflow).
   Treat changes to build scripts, partitions, translations, generated inputs
   and release automation as firmware work when they affect the build or output.
   Fix failures in scope and repeat affected checks. Identify inherited failures
   by reproducing them on the parent. Report any unresolved gap.
3. Give the coordinator the commit, parent, commands, results and evidence
   locations. Include before and after measurements, the cause of increases,
   and a short hardware checklist with expected results and signs of failure.
   Distinguish what ran from what is scheduled.
4. The coordinator checks the results against the task card, integrates
   passing work and sends the [digest](../../../AGENTS.md#integration).
   There is no independent review round or approval step.
