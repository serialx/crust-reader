# 2. What stays in C++ for now

2026-12-28

Keep the drawing kit (`GfxRenderer`), themes and sleep power sequence in
C++. After the pilot the maintainer will decide whether Rust should own
startup, tasks, the stores and the sleep sequence. The last decision will
be the chip platform (Arduino and SDK, plain ESP-IDF or esp-hal). Wait
for each decision before starting that work.

**Replaces** no earlier platform choice. This sets the limit for the
current work.

**Unchanged.** The current chip platform and the
[stop-and-ask rule for sleep and power](../../AGENTS.md#rules-that-always-apply)
still apply.

**Enforcement.** Check task scope and changes by reading.
