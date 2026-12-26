# Plugin scan order

The baseline is e292d1241, frozen in 448067e72. The [driver](Driver.cpp) lends the native code three
ordered roots, records handle releases and changes a quarantine marker between
the web filter and the entry read. It supplies only synthetic directory and
manifest data. It records subscribers, event sampling and append order without
writing an outbox.

[The runner](run.py) checks the boot call site, Settings and web readers. It
runs the [frozen native code](native.inc) and [its original readers](observer.rs.in)
against [the golden trace](order.txt.gz). The Rust owner runs the same cases
against [the same HAL fixture](Candidate.inc). The host archive includes
[the retired ABI](legacy.rs) only for pre-existing test clients. The Settings
store and web transport fixtures use [store.rs](store.rs) and [web.rs](web.rs).
The firmware does not link those modules.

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

Compare each fault series in order. Allocation numbers are local to a run.
The driver checks the number at refusal before the comparison matches each
native case. A directory string or list allocation now has a checked path.
The additional 59 refusals must not hide a missing original case. The web
reader sends 503, the refresh keeps the published table, and recovery still
performs every marker check if the unused output reserve fails.
