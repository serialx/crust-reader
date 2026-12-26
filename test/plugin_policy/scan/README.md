# Plugin scan order

The baseline is e292d1241. The [driver](Driver.cpp) lends the native code three
ordered roots, records handle releases and changes a quarantine marker between
the web filter and the entry read. It supplies only synthetic directory and
manifest data. It records subscribers, event sampling and append order without
writing an outbox.

[The runner](run.py) checks the boot call site and extracts the native bodies,
the settings readers and the web scan and list entry points. The host Rust
archive runs real discovery, subscription decoding and event emission.
[The observer](observer.rs.in) supplies just the surrounding host types and
a list visitor. It is compiled as a separate test object. No firmware symbols
are added for the test.

With the normal host workspace and its xp-ffi archive built, run

```sh
ctest --test-dir build/test -R '^plugin_scan_transcript$' --output-on-failure
```

Pass `--archive PATH --build DIR` to run.py for a standalone run. Add
`--fault close` to reverse handle release order or `--fault sample` to repeat a
web sample. The `release` and `clock` faults transpose adjacent observations
in the trace. All four must fail. No test accesses a released handle or string.

The generated cases cover short and overflowing names, first-root claims,
disabled and recovery scans, malformed and oversized manifests, a full table,
repeated refreshes and a refused web holder. Two workloads refuse each
checked Rust allocation in turn, including escaped key and metadata decoding.
The native vector reserves eight entries even on the existence path. Its
standard-library reserve has no recoverable refusal result. The test records
that call without forcing a native exception across the ABI.

Only use `--record` on the baseline to replace [the frozen native bodies](native.inc)
and [the compressed transcript](order.txt.gz).
