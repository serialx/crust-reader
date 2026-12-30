# 4. Compare against reference recordings

2026-12-28

Record once what the firmware of a confirmed step sends to the panel
(commands, bytes, refresh kinds and order), writes to the card and sends
on the network. Where a screen family runs on the host, a unit may compare
its output with that recording in place of a second build of its parent.
Show any intended change to the recording in the commit.

**Replaces** the required parent pair for those comparisons only. Once the
family's cases pass against the recordings, the unit moving that family
may delete its frozen C++ comparison base and test features. Text shaping
and UI comparisons need reference data first.

**Unchanged.** Use parent pairs to bisect. Keep all present checks for
each family until its recordings exist. At this decision date there are
none. REF1 makes the first. The [stop-and-ask rules](../../AGENTS.md#rules-that-always-apply)
still apply.

**Enforcement.** Compare outputs in the family tests. Check coverage and
changes to recordings by reading.

Amended 2026-12-30: recordings of a qualified release are reference data
for screen families, starting with crust.10. The unit moving a family or
a unit pruning tests may remove its frozen C++ comparison base, recorder
and test features once the family's cases pass against those recordings
and no kept test reads their output. Keep shared clients of a reference,
paragraph goldens and text shaping references until reference data exists
for them. A recording never replaces a physical check.
