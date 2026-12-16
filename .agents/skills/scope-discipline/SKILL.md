---
name: scope-discipline
description: Check a proposed change against the compatibility goal and existing owners.
---

# Check scope

Read [scope](../../../SCOPE.md) and [known differences](../../../docs/crust-differences.md).
Identify the matching release, the observed problem and the smallest
reproducer. Distinguish an implementation change, a Crust defect and a
change imported from upstream. Route unrelated feature requests as described
in [governance](../../../GOVERNANCE.md).

Trace the existing owner and callers before adding an API, dependency,
task or cache. Explain why existing mechanisms cannot do the job. Check
the effect on saved data, device behaviour, every affected profile and
the build. Apply the [stop-and-ask cases](../../../AGENTS.md#rules-that-always-apply).
Check that the final diff and tests cover only this purpose.
