# KOReader store and reader freeze

Use the [store oracle prerequisites](../README.md). From the repository root run

```sh
python3 -B test/store_oracle/build.py
python3 -B test/store_oracle/ko_freeze.py --build
```

Omit the first command if the pinned reference is already built. Omit
`--build` only when reusing the live binaries for the same sources.

The driver checks the full command digest before taking the KOReader records
from both pins. It compares file bytes, lock and I/O order, and each refused
allocation. Four additional cases compare the editor after a failed load.
On the parent, the next explicit save can write before a successful reload.

The lifetime test starts a fresh child for each side. The frozen store,
header and load adapter are copies from `fa730bb67`. The fragments in
`frozen/Calls.inc` come from the same revision of main, RustEpubResources,
ReaderSync and KOReaderSyncClient. The live build extracts the remaining SDK calls and observes the new Rust
option readers through test-only exports.
The HTTP sink captures the two scratch results without a socket. Each child
records releases through native teardown. A terminal allocation refusal
records the card and stops before teardown, as in the store oracle.

All inputs are synthetic. Bytes stay in anonymous memory or private pipes.
The only temporary trace file holds numeric events. The comparator must
detect a changed scratch byte, a changed reader answer and a release swapped
with the scratch clear. No test needs a real account.
