# Memory and image size

Check the selected board and its capabilities in
`freeink-sdk/libs/hardware/BoardConfig/include/BoardConfig.h:316` and
`lib/hal/HalDisplay.h:17`. C3 has no PSRAM. Keep it viable when using
capabilities on other boards. See [display retention](display.md).
Check [build profiles](../../docs/contributing/touch-and-ui.md#building-and-testing-on-other-devices)
before drawing conclusions about touch support or memory.

See `lib/hal/HalMemory.cpp:16` and `lib/hal/HalMemory.cpp:22`.
Budget internal RAM and PSRAM separately with `HalMemory::getInternalHeap()`
and `getPsramHeap()`, including `largestBlockBytes`; a combined free-heap
reading can hide internal-heap pressure. `HalMemory::allocatePsram()` returns
null rather than falling back to internal RAM. Preserve that failure contract.

### The Resource Protocol

1. Stack Safety: Keep local storage small. Verify the linked route below before moving scratch onto the stack.
2. Heap Fragmentation: Avoid repeated new/delete in loops. Allocate buffers once during onEnter() and reuse them.
3. Flash Persistence: Give large immutable tables static storage and const qualification so the linker can place them in flash. Check the build map for material memory claims; data needed while the flash cache is disabled must be in accessible internal RAM.
4. String Policy: std::string and Arduino String are acceptable in cold file-I/O/setup paths. Hot/render paths use std::string_view for read-only access and snprintf with fixed char[] buffers; an unavoidable std::string must reserve storage first.
5. User-facing strings follow the [translation workflow](generated-files-cache.md#translation-workflow).
6. `constexpr` First: Use `constexpr` for compile-time constants and lookup tables, and `static constexpr` for class-level constants. This enables constant evaluation; it does not guarantee flash placement or remove runtime storage in every use.
7. `std::vector` Pre-allocation: For bounded growth call `.reserve(N)` before any `push_back()` loop. Growth can keep old and new storage live together and fragment DRAM. When the final size is unknown, estimate conservatively.
8. SD Persistence Throttling: Settings, state, credentials, and other `PersistableStore` JSON files live on SD under `/.crosspoint/` through `HalStorage`; SPIFFS is not mounted. Guard redundant writes and debounce progress saves to avoid serialization, SD I/O, and `storageMutex` cost.
9. Fallible storage follows the [checked-allocation contract](coding-standards.md#heap-buffer-allocation); budget peak coexistence during container growth, not just final size.


### Flash size

Report image size and static RAM against the parent for every firmware
change. Explain each increase in one line. The image must fit its partition.
Inspect the map and compare symbols with `nm -S --size-sort` and `size`
(see `scripts/rust_size.py:69`).

Report each unit's own code: the functions and data that it adds, changes
or removes. The raw image also moves by 1 to 3 KB in code that a unit did not
touch, because call lengths and inlining choices change. A stack bound can
move in the same way, in source that the unit did not change. The unit
does not steer the compiler on its own to win such bytes back. Do not shape
the source, add attributes or reorder code for this purpose. Name the keys,
the frames and the cause in the hand-back. The limits and ceilings of the
audit still decide. Report a rise that passes them. Stop and ask if a rise
fails them.

Each step the coordinator judges the border counters and compares the
`default` image. CI checks the Linux `gh_release` size and stack on each
push. X3/X4 must stay within the budget, which is 5,446,960 bytes.
Build and audit the release slot locally at release qualification and when
a device session needs it. Use the same slot for both revisions.

At the batch tier build `default`, one profile of each family that a unit
of the step is specific to, and every board with less than 32,768 B left
under its own ceiling. Use `remaining` from [board_sizes.py](../../scripts/board_sizes.py)
for the last complete matrix. Count each profile once. CI builds all ten
profiles on each push. Repair a failed board build before confirming the next step.

Report measured rows in the step hand-back. For each extra profile give
its last measured step and size, current size, growth and total growth
since the named starting step against that board's room. Mark skipped
profiles as unmeasured this step. Add only complete matrices at release
qualification to [board_sizes.tsv](../../scripts/board_sizes.tsv).
Before publishing check all ten release files against their own ceilings.
See [decision 5](../../docs/decisions/05-budgets.md)
for all boards and how to report temporary and lasting growth.

Keep shared code small. Move common work out of templates, measure fields
multiplied across item arrays and check for duplicate inline bodies.
Use existing capability flags to exclude device-specific code when
appropriate. A runtime board test can leave unused code linked. Check the
cost of SDK updates on affected profiles.

## Heap comparisons

For the reader buffering decision require at least the requested bytes plus 60,000 bytes
of free heap. This is a local predicate, not a global heap target.
See `rust/crates/xp-ui/src/reader/render.rs:230`.

On unaffected boards compare heap start, static layout, allocation counts and sizes, total
requested bytes and largest block at each checkpoint. Match these values. For total free
heap only, allow up to 16 bytes per checkpoint for an identified scheduling
difference. Report individual block changes. Check this manually.
See `lib/hal/HalMemory.cpp:16`.

Compare static section boundaries, sizes and named objects, including alignment and
section membership. Accept reordered private addresses and record pure linker padding
changes only if object properties and Bluetooth region membership and sizes remain
unchanged.
See `scripts/rust_size.py:69`.

Use the same filter for radio, lwIP and NVS requests on both sides. Prove it stable on
three parent runs. If unstable, use deterministic network input on unchanged firmware
and retain live comparisons for transfers and files.
See `test/panel_reference/README.md:3`.

## Linked stack audit

Keep screen-specific scratch in its owner and isolate its dispatch so it does not enlarge
every screen’s shared frame.
See `test/stack_routes/linked.py:165`.

Identify every variable-length stack array and dynamic stack allocation on audited routes
and bound it from the disassembly.
See `test/stack_routes/linked.py:165`.

Rebind compiler-transformed edges from the linked instructions, recording call site,
frames, targets and totals. For indirect calls charge the deepest reachable target.
See `test/stack_routes/linked.py:688`.

Cap dictionary forward and recovery metric routes at 7,008 and 7,072 bytes respectively.
See `test/stack_routes/report.py:97`, `test/stack_routes/report.py:98`.

The growth margin exemption applies only to these keyboard routes. Keep all below or at
6,656 bytes. The references are `rust-keyboard-sdk-key-truncate-sd-open` (6,576),
`rust-keyboard-sdk-key-measure-sd-open` (6,448), `rust-keyboard-sdk-key-truncate-sd-read`
(6,000) and `rust-keyboard-sdk-key-measure-sd-read` (5,872).
See `test/stack_routes/budgets.py:13`, `test/stack_routes/report.py:163`,
`src/activities/ActivityManager.cpp:89`.

Allow at most 8,384 bytes on the inherited fatal sleep-cover bitmap failure log under
either recorded name. Keep the ordinary loop ceiling everywhere else in the audited loop
set.
See `test/stack_routes/budgets.py:25`, `test/stack_routes/budgets.py:236`.

For recorded routes use the linked X3 audit’s ceilings of 8,192 bytes for loop and 6,656
bytes for render, its stricter family limits and its named exceptions. Report complete
route changes and require at least 800 bytes of margin on growth except for the listed
keyboard paths.
See `test/stack_routes/report.py:70`, `test/stack_routes/budgets.py:31`,
`test/stack_routes/screen_stack.py:630`, `test/stack_routes/report.py:97`.

Include both returning and fatal continuations, distinguishing caught exceptions from
termination. Prove a removed continuation is absent from the linked image and qualify new
rejection and band paths separately.
See `test/stack_routes/report.py:79`, `test/stack_routes/linked.py:688`.

Keep at least 2,048 bytes of physical reserve on the 16,384-byte X3 loop stack and 1,536
bytes on the 10,240-byte render stack. The physical render limit is 8,704 bytes.
Check each stored replay, each corrected text route and each recorded route joined to a
replay against two ordinary limits. In memory, allow 7,392 bytes on loop and 6,112 bytes on
render. With all conditions, allow 8,512 bytes on loop and 7,360 bytes on render. "In
memory" leaves out three conditions, and "all conditions" charges each of them:

1. a paint opens a card font file;
2. the text needs Indic shaping;
3. a page picture is read from the book again, because its pixel cache and its picture
   file are both gone.

The deepest routes use 6,944 bytes on loop and 5,952 on render in memory, and 8,016 and
7,024 bytes with all conditions. That leaves 448 and 160 bytes of room in memory, and 496
and 336 bytes with all conditions.
See `test/stack_routes/budgets.py:42`, `test/stack_routes/budgets.py:43`.

Some [named paths in the audit](../../test/stack_routes/README.md#replay-ceilings)
were above an ordinary limit once. Until 30 December 2026 each had a ceiling of
its own, the measured size of that path, so the path could not grow. The
maintainer retired these ceilings. A named path is judged by the in-memory
limit of its task, 7,392 bytes on loop and 6,112 bytes on render, with all
conditions too. One recorded route joined to a replay keeps a ceiling of
7,728 bytes on loop. On loop the names cover plugin toasts after a join in
the Wi-Fi picker, Transfer return and exit (including the two inherited
labels), manual sync join, and the settings editor return popup. On render
they cover section popups over splash, Text Settings and recorded Settings
list options, catalog and KOReader settings options, and Home cover loading.
See `test/stack_routes/README.md:339`, `test/stack_routes/budgets.py:42`,
`test/stack_routes/budgets.py:53`,
`freeink-sdk/libs/ui/FreeInkUI/src/FreeInkUI.cpp:13`,
`src/activities/ActivityManager.cpp:89`.
