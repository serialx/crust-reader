# Step 57 X3 recordings

[The index](step57/index.json) describes stock X3 runs of step 57. [The group list](step57/groups.tsv)
counts each case once, including theme, inversion and orientation variants in the full matrix.
Run `python3 test/reference/groups.py` to reproduce the table. The selector in [groups.py](groups.py)
uses photographed activities and named Settings children. A keyboard in a bookmark or library search
does not make that group a Settings case. Boot includes the splash and the transfer up to the first Home
refresh. Supplemental lanes and live protocols are outside this set.

## Use a recording

Run from the repository root with the [UI harness prerequisites](../ui_screens/README.md).
The index check regenerates case definitions and public fixture hashes locally.
It needs neither the store nor an emulator. It cannot establish blob integrity.

```sh
R=test/reference/reference.py
python3 "$R" verify --index-only
python3 "$R" list
python3 -m unittest discover -s test/reference
```

The store defaults to `~/pio-slots/crust-reference`. Pass `--store DIR` and `--index FILE`
before the verb for a separate copy. Export requires a new archive path. Import needs
the exact index from git and the SHA-256 printed by export. It checks all referenced
parts before publishing any. Use a new directory for each tree export.

```sh
python3 "$R" verify
python3 "$R" export "$D/step57.zip"
python3 "$R" --store "$D/restored" import "$D/step57.zip" "$SHA256"
case_id=x3-o0-d0-general
python3 "$R" show "$case_id" inputs
python3 "$R" show "$case_id" steps
python3 "$R" show "$case_id" manifest
python3 "$R" export-card "$case_id" "$D/card"
python3 "$R" export-pictures "$case_id" "$D/pictures"
```

For a comparison, capture **only the candidate** with the ordinary receipt runner.
Its `parent` verb is the single-image capture mode. Give it a new, empty cache and
output directory. A cache hit is refused. Use the same emulator release and binaries.
The example takes one slot. Set BUILD, IDENTITY and GDB to the candidate build directory,
emulator identity JSON and GDB executable. D is an existing scratch directory.

```sh
python3 test/ui_screens/receipts.py parent --build "$BUILD" --emulator-identity "$IDENTITY" \
    --gdb "$GDB" --jobs 1 --store "$D/fresh-cache" --out "$D/candidate" --cases "$case_id"
python3 "$R" compare "$D/candidate"
```

To make a reference from a fresh step 57 capture, use
`python3 "$R" --index "$D/new.json" record "$D/capture"`. Both verbs take one or more
receipt directories and optionally `--cases NAME ...`. Record appends new cases only.
It checks the original BIN and its [allocator-trace staging](../ui_screens/guard_pair.py),
which substitutes the complete ELF hash in the application descriptor and reseals the image.
V1 accepts only stock X3 contracts without clipping or vocabulary time sidecars.
It reports protocol unavailable. Use the ordinary pairs for other lanes and for network
heap escalation. The unit heap result comes from [network_heap.py](../ui_screens/network_heap.py)
with `record=True`. A network rise reported as record is not an acceptance at the batch tier.

## Published CrossPoint 2.1.0 on X3

Use the same fresh Crust `parent` receipts as above. Select cases from
[`cases` in the published index](crosspoint-2.1.0/index.json). The `excluded`
map gives a reason for every other stock X3 case. Capture of the release BIN
replaces log barriers with quiet periods. Check both pictures before attributing
a new difference to firmware.

```sh
python3 test/reference/crosspoint.py compare "$D/candidate"
```

Success is silent. A new difference, excluded case or invalid recording exits
nonzero. Each shot lists the SHA-256 of the dimensions and decoded RGB pixels,
then the PNG key in the same local store. Refresh lists index physical
waveforms in `kinds`, in order for startup and each named window.
Card lists index path and SHA-256 pairs in `files`. A match can be the published
value or the case's recorded exception in `accepted`. Follow its `causes` to
the classification and reason. Only listed clock and vocabulary ID fields,
screenshot uptime, the check build's dated sleep-cache path and image cache
suffixes get special handling. A new version string can change
the pixels again. Heap, SDK calls, timing and raw wire framing are outside this check.

### Home and status bar guards

The published index also covers [RoundedRaff Home with the clock](roundedraff-home-clock.json),
the SD font status preview with a battery percentage, and the dark preview.
The first two are supplemental so the stock coverage matrix and step 57
inventory stay unchanged. The percentage case inherits the stock preview
with only the battery settings changed. The dark case uses the stock group.

Use the same build and emulator arguments as for a stock receipt.
`guard_receipts.py` enables the extra groups for the Crust capture.
The ordinary `crosspoint.py capture` accepts each name for the published BIN.

```sh
python3 test/reference/guard_receipts.py parent --build "$BUILD" --emulator-identity "$IDENTITY" \
    --gdb "$GDB" --jobs 1 --store "$D/guard-cache" --out "$D/guards" --cases \
    x3-o0-d0-roundedraff-home-clock x3-o0-d0-draw-sd-preview-percentage x3-o0-d1-draw-sd-preview
python3 test/reference/crosspoint.py compare "$D/guards"
```

### Retire repaired causes

Run `python3 test/reference/crosspoint.py retire CAUSE ...` with the codes
from the published index. This edits the index. An exception disappears
when you retire all its causes together. If a cause remains, add
`--proof DIR` with fresh Crust receipts for every such case. The tool
checks the case against the revised exceptions before writing the index.
For a shared picture or refresh, the new observation must differ from
both the published value and the old exception. Inspect the result to
confirm the remaining cause explains it. For a repaired dialog, the
saved screenshot must match the published bitmap even when the uptime
in its name differs.

## Format and invalidation

Every case inherits the index version, producer hashes and emulator identity. Keys are SHA-256
of the original bytes, stored zlib-compressed at `DIR/first-two-hex/key`. JSON parts use
UTF-8 with sorted keys, no whitespace and unescaped Unicode. Seed inventories are also
in the index, keyed by the seed digest. Entries give the absolute card path and the pair
of file digest and byte count. The bytes are the files used by [capture.py](../ui_screens/capture.py)
lines 438–486, after verifying the generated contract, source files and FAT seed hashes.
Export restores file times to local midnight on 1 January 2024. Directory order, FAT sectors
and free space do not follow from a plain tree.

Use `show CASE PART` to inspect any of these parts.

| Part | Contents and judgment |
| --- | --- |
| inputs, steps, seed | Replay parameters, ordered portable actions and staged files. Checked before comparison. |
| panel | Complete ordered CS stream and SDK requests. Only the RESET wall clock is removed. |
| refresh | Per-screen requests, controller modes, counts and startup. One SDK request can trigger several physical refreshes. |
| shots | Paths and PNG digests. Verify the files, then compare decoded pixels. |
| frames | All sampled PNGs, including intermediate frames. Verified for integrity only. Frame sampling and filenames depend on timing. |
| card | Final file hashes. The stock comparator preserves screenshot order, prefix and contents while ignoring validated uptime suffixes. |
| heap | Marks, peaks and paired adjustment evidence. The raw allocation trace is not required to judge the recorded values. |
| manifest | Portable screen observations and effective contract for [compare.py](../ui_screens/compare.py), including themes, shaping and startup checks. |

The original receipt must be fresh and use the current capture sources. For a lasting entry,
[recording.py](recording.py) hashes whole producer files or the listed functions and constants
from mixed modules. Keep this dependency list current when moving code. Changes to capture,
fixture generation, instrumentation, FAT staging, wire decoding, heap extraction or emulator
identity invalidate the index. To prove a producer edit leaves observations unchanged,
run `python3 test/reference/reference.py restamp DIR` with fresh step 57 receipt
directories (one or more, without case filters). The comparison rules above still apply.
Supply every indexed case unless the exact change has a reviewed caller analysis.
For PIC58, supply one case per group in the group list and every indexed
`reader-index-failed` case. For TOOLS66, supply one case per group and every
indexed case whose group has the `boot-exit` fault. The minimum is always 60.
A successful proof records the old and new keys, count and SHA-256 of the
sorted JSON array of case names.

For fresh step 57 recordings and restamps, use one of the two complete
builds pinned in `recording.STEP57_IMAGES`. Both have the same check BIN.
The trace copy embeds the digest of the whole ELF, so its BIN must match
that ELF. A machine without either build needs a copy of a pinned build.

The wire observer key covers `wire.c` and all headers it uses from the
emulator’s own `include` directory, including transitive dependencies.
Each machine compiles the observer with its own tool chain. GLib,
compiler and system headers can differ even when the observer produces
the same result. New capture metadata keeps their combined digest and
the compiled plugin digest for diagnostics only. To check that a machine
observes the same results, reproduce indexed cases on it. FIX59B
reproduced 38 cases on the Mac mini.

For raw receipts, keep the QEMU include directory in place and use the
compiler and GLib development files from `setup_emulator.py`. The index
alone checks `wire.c` and the recorded QEMU header digest without the
installed emulator. To migrate the old binary or combined header key,
`restamp` requires the same group coverage as PIC58. It checks the
other emulator fields, updates the pin in recording.py and both indexes,
and records the old and new digests in the proof.

Other emulator changes need a new baseline. The effective contract includes navigation, waits, inputs,
faults, gauge and screen definitions. Recompute it per case instead of using the whole suite hash.
Paths, selection, report, store and judgment code do not invalidate a recording. Producer
source edits are conservative, including comments inside a selected function.
The version must change if the serialization or meaning of a part changes.

## Host replay inputs

The stock emulator supplied the following values. The step 57 general case's About shot
and the RTC startup log are witnesses. A null means the capture does not establish the value.

| Input | Source and interpretation |
| --- | --- |
| RTC and time | 2026-01-01 09:00:00, guest clock, sleep off. See capture.py:15,457–470 and src/main.cpp:999–1013. Advance guest time from this seed. There is no fixed host start time. |
| Battery | Default displayed charge 80%. Apply BQ27220 overrides from inputs, including +80 mA when charging. Default raw current and voltage are unknown. See capture.py:31–41 and lib/hal/HalPowerManager.cpp:205–224. |
| Identity | Station MAC 52:54:00:12:34:56. About reads src/activities/settings/AboutHardware.cpp:13–43. Device xteink_x3, ESP32-C3 rev 3, 16 MB flash, UC8253 792×528, no touch or frontlight, RTC and tilt present. SD size 2050 MiB in the run metadata. About shows 2.0 GB. The build reports 2.0.0-dev-serialx/riir-p9-o2-ui-539ebafc. |
| Randomness | No seed recorded. Do not assume deterministic random values. Examples are src/util/PluginEventIo.cpp:52 and src/vocabulary/VocabularyStore.cpp:64–66. |
| Settings | Export /.crosspoint/settings.json and /.crosspoint/state.json with the other seed files. Check stored and requested theme separately, including Grid injection and fault setup. Default Lyra is 1. See src/CrossPointSettings.h:306,353,495, src/components/UITheme.cpp:25–30 and src/main.cpp:699. |
| Observations | Ghosting and animation off. The manifest includes theme observations. The fault name identifies the harness setup in [fault.py](../ui_screens/fault.py). A host must supply the corresponding state. |

Follow steps in order. A press includes both edges. The default hold is 150 ms.
The third field overrides milliseconds, for example `press:down:1600`.
Keep explicit `wait:N` guest seconds, input quiet periods, long presses and release timing.
Use the case pacing, including zero values. `ready`, `wait-log` and `wait-quiet` are
emulator barriers. A wait-screen barrier waits for a display change and expect-log
is an assertion. On a host wait for equivalent startup, state change, timeout or paint
completion before continuing. The first watched case waits through the ten-second report.
Marks, shots, heap snapshots and injected HMP theme probes observe the run. They are not
button events. See capture.py:44–47,89–116,126–162 and receipts.py:74–82.

## Panel proof on the Mac

The [wire plugin](../panel_reference/wire.c) hashes sequential pairs of octets
`[D/C, byte]`, with 0 for command and 1 for data. In each record the command octets
are concatenated as lower-case hex or a dash for none, followed by decimal octet count
and the SHA-256 of all tagged pairs. Include zero-length intervals and reset markers.
X3 counts 0x12 commands. An X4 SSD1677 implementation would count 0x20 and use the
driver ctrl2 observations. X4 UltraChip controllers need their own refresh observations.

For [Bus](../../rust/crates/xp-display/src/lib.rs) each cmd, data8, data_span or cmd_data
is one CS. A txn_begin through txn_end is one CS across every write. A plane has a
command CS followed by a data CS with the specified row order. The recorder emits a
little-endian u32 tagged byte length before each interval. The decoder hashes that
stream in the same form as the plugin. The SDK request kind comes from the caller.
Neither clock calls nor busy polling enter the digest.

```sh
export RUSTUP_TOOLCHAIN=1.99.1
rustc --edition 2021 --crate-type lib --crate-name xp_display --cfg 'feature="uc8253"' \
    rust/crates/xp-display/src/lib.rs -o "$D/libxp_display.rlib"
rustc --edition 2021 test/reference/bus.rs --extern xp_display="$D/libxp_display.rlib" -o "$D/bus"
python3 "$R" export-pictures x3-o0-d0-boot "$D/boot-pictures"
python3 test/reference/panel.py "$D/bus" "$D/boot-pictures"
```

The proof checks the initial RESET and two empty GPIO intervals separately. It feeds the
recorded splash bitmap to native Uc8253 begin and fast display. The next 66 CS rows
include two physical refreshes and the old-plane sync. This checks controller framing
and data for one frame. It does not exercise boot rendering or hardware timing.
