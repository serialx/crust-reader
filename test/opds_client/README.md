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

The `XP_OPDS_HTTP` table in `src/network/OpdsHttpPhysical.cpp` initializes one block
allocated by Rust and lends the existing HTTP leaves. The firmware and
this fixture compile the same file. Its diagnostics discard all arguments.
The startup checks reject short and misaligned blocks, verify that a
failed begin releases its client, reset the challenge, and reuse a block
for 64, zero and two headers. They mutate the source after the first
lookup to check that the ordered snapshot owns its bytes. Each response
must release that snapshot before the next client can be acquired.

Each case compares binary records in memory, including ordered requests,
chunk cancellation, phases, status, links, rows, auth state, token writes
and independent download credentials. The synthetic late failures change
the final status after delivering a 200 body to exercise parser reset.
Credential scope cases deliberately include cross-host and plain HTTP
password posts required for parity.
The book, cover and license cases run the browser transfers of the
Rust OPDS owner (`download_book`, `download_cover` and `fetch_license`
in `http_transfer/opds.rs`) against the native browser code they
replace, copied from `OpdsBookBrowserActivity.cpp` at f02a9e88d. They
cover the one 401 retry and the cases without a retry: foreign
origin, plain HTTP, redirected answer and a status other than 401.
File leaves record their operations instead of writing files. Never print traces or input payloads.

Each JSON row gives SDK peak bytes, Rust peak bytes and the number of
Rust allocations failed individually. The meter counts live requested
C++ new and Rust allocator bytes, including simultaneous old and new
storage during growth. It excludes script and trace storage, stack, C
library malloc outside new, padding, TLS and the real socket/header store.
The script retains the original headers. The Rust column also includes
the native snapshot and a 128-word client block (1024 bytes on a 64-bit
host, 496 on C3). The SDK column uses a fake that returns a reference.
The pinned SDK copies the headers by value in `SecureHttpClient.h` lines
407–412. Its vector and string allocations can still abort on firmware
with exceptions disabled. The fault sweep covers Rust allocations only.
