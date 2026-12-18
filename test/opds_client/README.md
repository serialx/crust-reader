# OPDS client parity

Run `RUSTC_BOOTSTRAP=1 python3 test/opds_client/compare.py` from the checkout
with the pinned SDK and Rust toolchain, C++20 and Expat. Both configurations
use synthetic replies. No socket, account, device or SD card is needed.

The SDK path uses OpdsClient, OpdsHttpTransport and HttpDownloader. The
Rust path implements the browser Client trait. Its visit fixture substitutes
text storage, row presentation, token storage and the Details child. Both
paths use the reader's Rust URL builder, catalog GET and direct form transfer
with native string leaves. The fake records calls at the HTTP client, before
socket framing. Basic is recorded as the two arguments to setBasicAuth.
The SDK's implicit path uses the separate OPDS auth fake. Rust uses one
physical send and borrows ordered header pairs before release.

Each case compares binary records in memory, including ordered requests,
chunk cancellation, phases, status, links, rows, auth state, token writes
and independent download credentials. The synthetic late failures change
the final status after delivering a 200 body to exercise parser reset.
Credential scope cases deliberately include cross-host and plain HTTP
password posts required for parity. Never print traces or input payloads.

Each JSON row gives SDK peak bytes, Rust peak bytes and the number of
Rust allocations failed individually. The meter counts live requested
C++ new and Rust allocator bytes, including simultaneous old and new
storage during growth. It excludes script and trace storage, stack, C
library malloc outside new, padding, TLS and the real socket/header store.
The script retains the response headers for both clients. The native SDK
getHeaders copy must be budgeted separately when switching the firmware.
