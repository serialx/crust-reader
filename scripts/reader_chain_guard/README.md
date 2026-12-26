# Reader language crossings on default X3

Use this audit to find the Rust callers of a native function and the first
Rust functions it can call back. A second call site or a longer route can
reach the same endpoint. The [native port gate](../rust_ports/README.md)
owns route permissions, owners and dynamic slot locks.

## Check the source

From the matching Git checkout, with Python 3.10+ and a host C++ preprocessor
on PATH, run

```sh
python3 scripts/reader_chain_guard.py --check-sources
python3 test/test_reader_chain_guard.py
```

CTest runs the second command as `reader_chain_guard` in the default host lane.
It checks the live reader and exercises failures on temporary copies. An
export without Git metadata can exercise the source and synthetic tests only.
Both audit modes require the SDK gitlink to match [roots.json](roots.json)
and check the local SDK revision if initialized.

The source check reads the three initializers wired by
[ActivityManager::begin](../../src/activities/ActivityManager.cpp). It
compares their active outer designators in order with the preprocessed ABI
fields from the [port policy](../rust_ports/policy.txt). It checks the
Runtime assignments and selected expressions at callback producers and
consumers. For example, showing a popup copies the labels immediately.
Handling input calls the saved choice with the selected index.

## Inspect a linked image

Use a matching default ELF and map, with RISC-V `objdump` and `c++filt` on
PATH. For the normal build directory run

```sh
python3 scripts/reader_chain_guard.py --elf .pio/build/default/firmware.elf \
  --map .pio/build/default/firmware.map --report .pio/reader-chain-report.json
```

Use `--objdump` to specify the tool path. An optional `--objects` JSON array
must match the map's LOAD inventory. The audit pairs the ELF and map, reads
the actual table words and follows each callable root. It uses the policy's
startup patch symbols for zero-initialized Runtime slots, skips the reserved
word and the font context, and descends into the clipping table. Each named
callback family, binding origin and Rust target must resolve. Missing or
inconsistent evidence exits 2.

In report schema 2, inspect `root_tables` and `source_callback_roots`, then
`boundaries` for callers, individual sites, first returns and shortest
witnesses. The report distinguishes source evidence from machine edges.
Compare `native_contract` and `contracts` across builds to find changes
behind unchanged endpoints. Physical permissions live only in the port policy.

The linked audit runs on demand. Counts and hashes are diagnostic. A successful
run can still report unresolved indirect sites or external calls. Object ranges
supply language provenance. Calls, tail jumps, data references and callback
candidates can suggest infeasible paths. Compiler changes can hide edges or
alter hashes. Source expressions are review anchors and do not prove dynamic
dispatch or callback lifetime. Review `unresolved_indirect` even where there
are candidates.
