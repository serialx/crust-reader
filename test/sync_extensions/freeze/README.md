# SYNC1 physical effects

Run on the parent and candidate with the same host C++ library and SDK stubs.
Pass the parent effects file to the second run. The CTest entry also runs the
boundary cases and mutation checks independently.

```sh
python3 test/sync_extensions/freeze/run.py build/test/xp-ffi-host-target/*/release/libxp_ffi.a build/before
python3 test/sync_extensions/freeze/run.py build/test/xp-ffi-host-target/*/release/libxp_ffi.a build/after --compare build/before/effects
```

A and N count Rust heap calls and C++ new. B and C are attempts to get the
shared buffer and client. H is the heap gate, I the TLS mode call, U the URL,
h a header value, G/P/W the request kind and payload length, R the response,
E the end call, L a diagnostic. Only operation codes and lengths leave the
process. The SDK double checks field order and values before returning.
The two bounded sinks run at both allocation gates, on refusal, incomplete
responses, exact fit, one byte short and server failure. KO JSON conversion
also receives an allocation refusal. The golden and loopback suites compare
complete bytes and exercise mapping, decision and interrupted-write cases.
