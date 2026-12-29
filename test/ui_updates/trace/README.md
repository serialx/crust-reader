# Update ownership trace

Run `ctest --test-dir build/test -V -R '^ui_updates_owner_trace$'` after
building the host archive. To keep the raw transcripts, give `verify.py`
the archive path and an existing output directory. Each process runs one
scenario and one allocation schedule. Both languages write to the same
stream. The allocation counter is global to the process.

- `stage.py` takes the real canvas, storage methods, driver, lock guards,
  model, two-pass manifest parser, paint and replay from the checkout.
  The host aligns the same 18-word record buffer for 64-bit pointers.
- `Trace.cpp` observes the native banks. `driver.rs` provides the schedule.
  `services.rs` supplies public in-memory service responses. `panel.rs`
  replaces the downstream painter and transfer with synchronous observers.
  The current-source check, bank validation, progress calculation and
  decision to publish are production code. Pixel and panel comparisons
  belong to the emulator. The separate canvas loan test covers contention.
- `j5h.golden` freezes J5H e59db9b66 with the FIX59B popup geometry.
  For the 528 × 792 fixture the card moved from (66, 342) to (67, 327)
  for OTA and from (66, 331) to (67, 316) for cache. Its width went
  from 396 to 393. The inner measurement went from 376 to 373.
  MODEL65 adds a borrow flag beside the runtime pointer on the 64-bit host.
  Across 503 raw traces, only two events changed. The `owner-size` event
  grew from 448 to 456 bytes in all 503. The second allocation
  (`alloc 2 rust`) grew by the same eight bytes in the 450 traces that
  reached it. The shipping cell replaces the pointer with the flag.
  The columns give the case, SHA-256
  of the ordered normal events, and SHA-256 over the ordered hex digests
  of all checked refusals. Compare the raw events before changing a test.
  The runner does not update this file.
- Each allocation gets a one-based identity, also recorded at release.
  Raw traces contain host bytes. The portable comparison uses element
  counts for ABI-dependent C++ types. It records text bytes independently
  of the host library's short-string storage. The checker refuses every
  observed request in turn and compares its prefix with the original.
  For native vector or string growth with no return path, the probe ends
  with an `abort` event giving the request ID and site and exits with
  status 86. On J5H these requests use throwing new and the linked
  exception allocation wrapper calls abort. The host does not trigger
  a panic or simulate a successful return or cleanup. The marked reason
  and message describe the linked C3 abort path. Only the address in
  the panic message is masked. The firmware disassembly establishes
  which handler actually calls abort on the target.
- Six negative controls change completed transcripts only. No test visits
  released memory. The production locks, current bank IDs and record
  identity guard every borrowed access in the fixture.
