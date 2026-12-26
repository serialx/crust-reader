# Setup, startup and activity order

Run from the repository root with the project's host dependencies and Rust toolchain.

~~~sh
cmake -S test -B build/endt
cmake --build build/endt --target end_oracles --parallel 4
ctest --test-dir build/endt -L '^default$' -R '^endt_' -j4 -V --no-tests=error
~~~

[prepare.py](prepare.py) builds three separate programs for each of the ordinary
and vector configurations. The reference reads only the 26 checked
[source slices](frozen) from J5a at
`befe274d4d72d4512c74efc2e8d1f2247e37535d`. [SHA256SUMS](SHA256SUMS)
pins these slices. Live reads the worktree. Planted changes just the reference
in the build directory and enables one numbered mutation per run.
All three share the host probes and C ABI declarations. No product archive is
linked. For a future port, replace only the live side of the affected boundary
and keep the same event sink, cases and frozen bodies. A removed source or
changed extraction anchor should fail the build until that wiring exists.

The generator drops SDK includes, substitutes a traced mutex, and omits the
unrelated Rust input and power modules and the target speed attribute. Both
the J5a callback and STORE2 B's split loader can run in this harness.
[Split.rs](Split.rs) substitutes the document loan for the latter.

## Cases and limits

* **endt_setup** runs 232 cases through `src/main.cpp:840–1205`.
  [Boot.h](Boot.h) supplies the HAL observations, synthetic wake and RTC
  values, button mapping, board branches, missing SD, splash and frame
  outcomes. The display helper runs its C3 and reduced-font path. These
  are branch probes, not full board builds. [Stores.h](Stores.h) supplies
  parsed model outcomes to the real migration decisions and transaction.
  Settings, KOReader and OPDS servers request saves. A failed write leaves
  just that upgrade pending for a simulated second boot. There is no
  immediate boot retry. The token hook is a separate forced case because
  `settings.rs:533–605` sets resave only on the server path. The recents
  call, timezone, locale, theme and subscriptions are observable boundaries.
  Use the [store oracle](../store_oracle/README.md) for actual document
  decoding, allocation order and card contents.
* **endt_route** runs 136 cases through the same setup, with the real
  `ActivityManager.cpp` navigation methods. It records guard reads, the
  path copy and argument, state at save, launch kind and flags, caller
  errors, power suppression and the wrapped boot deadline. A synthetic
  96-byte path forces two native string allocations on ordinary reader
  resume and one on silent resume. Refusal throws only in the host process.
  The outer case records where native execution stopped. It supplies no
  fallback. A failed save still proceeds to launch.
* **endt_reentry** runs 20 cases. [Manager.h](Manager.h) schedules the
  manager's real task trampoline until its next empty wait. It records
  coalescing, theme waits, waiter rejection and notification under the
  render and power locks. [Navigation.rs](Navigation.rs) drives
  `xp-ui/src/app/mod.rs` with re-entry from owner destruction, entry and
  result delivery. Refusing the first parent reserve checks rollback before
  suspension and a successful retry. Rust remote and idle paths use the
  installed native try-lock. [Reentry.h](Reentry.h) exercises the host-only
  legacy adapter with the Rust scene gate and a scripted publication,
  failed paint, cancellation and retry. Seven copy cases exercise
  the frozen `ViewerPhysical.cpp:113–139` including cleanup after failed
  replacement. [Navigation.rs](Navigation.rs) runs the idle input case on an empty stack.
  Its live-only entry calls the Rust copy through the
  [same file and allocation wrappers](../viewer_cover/live.py) as the cover tests.
* **endt_vector** runs three cases against the dual-core vector branch of
  `ActivityManager::loop`. Check failed recovery, an occupied render lock
  and successful recovery, including the update before unlock.

## Reading a failure

Each banner starts a scenario. Events carry three scalar fields followed
by task, render owner, critical depth and power lock depth (`t r m p`).
Zero means no owner, 1 loop, 2 render, 3 competing caller. Store IDs 0–6
mean state, settings, recents, KOReader, servers, tokens and LCP.
Notification and model events are synchronous. No hardware or real worker
threads run. Logs record the tag and format fingerprints only. Display and
render probes record calls, without emulating a physical panel.

[compare.py](compare.py) checks reference anchors, compares every line and
reports the first difference with its one-based position within the case.
The same comparison must reject each mutation at the pinned position.

| Fault | First difference | Expected → planted |
|---|---|---|
| 1 Swap locale and KOReader | normal 0, 44 | locale → lock |
| 2 Skip upgrade write | upgrade 0, 44 | lock → timezone |
| 3 Eager Back | priority 0, 93 | path.empty → back |
| 4 Panic beats recovery | priority 3, 94 | recovery → panic |
| 5 Deliver under guard | navigation 0, 21 | give → deliver |
| 6 Miss waiter | waiter 0, 24 | notify → power.give |
| 7 Leak superseded owner | navigation 2, 8 | drop → before |
| 8 Leave failed temporary copy | replacement 1, 11 | copy.remove → copy.close |
| 9 Skip rejected Back | adapter 2, 26 | effect → critical.enter |
| 10 Skip push rollback callback | navigation 3, 11 | rollback → drained |
| 11 Block on runtime try-lock | ownership 0, 3 | try → take |
| 12 Block on font recovery | vector.failed 0, 2 | try → take |
