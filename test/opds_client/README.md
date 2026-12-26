# OPDS client parity

Run `RUSTC_BOOTSTRAP=1 python3 test/opds_client/compare.py` from the checkout
with the pinned SDK and Rust toolchain, C++20 and Expat. Both configurations
use synthetic replies. No socket, account, device or SD card is needed.

The SDK path uses OpdsClient, OpdsHttpTransport and HttpDownloader with
the native browser steps copied from `OpdsBookBrowserActivity.cpp` at
f02a9e88d: onEnter's set-up, fetchFeed with persistTokens, and
downloadBook's loop through `CatalogActivity::downloadFile`. The loop in
`Oracle.cpp` stays pinned to that revision. The later [native catalog
reference](../plugin_catalog/native/activities/CatalogActivity.cpp) is used
by the UI tests. The Rust path
compiles the shipping browser steps unchanged:
`app/catalog/opds/requests.rs` (the server copy and token key, the client
set-up of `Opds::connect`, `fetch` with the token write, and
`download_book` with its one retry) and the shell's
`shell/transfer.rs` and `shell/physical.rs`. `shipping.rs`, `catalog.rs`,
`shell.rs` and `driver.rs` give them the firmware module tree. The
stand-ins carry no credential decision: text storage, the shell's status
line and model, the transfer storage of `CatalogPhysical.cpp`, and the
store write, which records its four fields. Both paths use the reader's
Rust URL builder, catalog GET and direct form transfer with native string
leaves. The fake records calls at the HTTP client, before socket framing.
Basic is recorded as the two arguments to setBasicAuth. The SDK's implicit
path uses the separate OPDS auth fake. Rust uses one physical send
(`Http::hop`) and borrows ordered header pairs before release.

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
The book cases run the shipping download loop through the shell's
`transfer::run` and compare the request, the one 401 retry with the
redirect flag and origin check, the token write after the sign-in,
`lastDownloadStatus` and the downloader status. Cover and license run
`download_cover` and `fetch_license` from `http_transfer/opds.rs`. Server
cases cover inactive header rows, a URL that normalizes, plain HTTP
servers with basic, bearer, refresh and implicit sign-in, and the token key
of a guest. Three book cases get a real 401 whose retry sign-in fails
without a memory fault; they keep the Unauthorized result as on native.
Every injected fault must release all memory and end the case with the
memory error, including a fault inside the download retry's sign-in
(the native browser aborts there). The fourth JSON column counts faults
the shipping code absorbed and must be zero; the fifth counts faults
inside that sign-in.

Pass `--store-oracle <dir>/oracle` with the binary that
`test/settings_store/run.py --build <dir>` builds. Every case's token
writes are then replayed on `OPDS_TOKENS.put` and on
`settings/browser.rs`, and the token file is compared byte for byte after
each write, also with a failing SD write. The settings_store oracle
compares the LCP passphrase and device identity files the same way.
Not covered on host: the LCP license fulfilment POST, enrolment and
unlock requests (they need a release key, which a fixture must not
contain), and the shell's progress pump and cancel button.
File leaves record their operations instead of writing files. Never print traces or input payloads.

Each JSON row gives SDK peak bytes, Rust peak bytes, the number of
Rust allocations failed individually, the faults absorbed and the faults
inside the download sign-in, then the largest single allocations for
the SDK and Rust paths in bytes. The meter counts live requested
C++ new and Rust allocator bytes, including simultaneous old and new
storage during growth. It excludes script and trace storage, stack, C
library malloc outside new, padding, TLS and the real socket/header store.
The script retains the original headers. The Rust column also includes
the native snapshot and a 128-word client block (1024 bytes on a 64-bit
host, 496 on C3). The SDK column uses a fake that returns a reference.
The pinned SDK copies the headers by value in `SecureHttpClient.h` lines
407–412. Its vector and string allocations can still abort on firmware
with exceptions disabled. The fault sweep covers Rust allocations only.
