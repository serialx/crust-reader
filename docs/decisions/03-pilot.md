# 3. Try the new structure on Settings first

2026-12-28

Run the Settings pilot before porting CrossPoint 2.2.0. If 2.2.0 ships
before the maintainer judges the pilot, port it first on the present
structure. Wait until the maintainer has seen the results before moving
other screen families.

**Replaces** no earlier record. If the pilot costs memory
or speed that cannot be won back, keep the platform layer and leave the
screens as they are.

**Unchanged.** All release budgets and the compatibility goal still apply.

**Enforcement.** The maintainer reads four results.

1. Run the family's cases on the host and match the recorded panel bytes.
   Name what the host cannot reproduce and keep those cases in the emulator.
2. Show that the release image meets every budget and that heap and stack
   use are no worse for those cases.
3. Check that the family has no unsafe code, C names or test features.
4. Report before and after counts of lines, `unsafe`, exports and imports.
   Measure CPU seconds to check one change in the family before and after.
