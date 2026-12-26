# Native clipping sync through the Rust store

The default host lane runs both release fixtures and the Rust comparison
(`ctest -R clipping_sync`, see [CMakeLists.txt](CMakeLists.txt)). Run
`ARDUINOJSON_DIR=/path/to/ArduinoJson/src sh test/clipping_sync/run.sh`
from the repository root for the standalone comparison. Use ArduinoJson 7.4.2.

The loopback test runs the release client and Rust client on identical notes.
The pinned SDK sends plain HTTP through the host WiFiClient to 127.0.0.1.
The fixture compares headers, methods, paths, bodies, retries and file writes
in memory. One failed upload uses HTTP 500 and another waits for the SDK timeout.
The server closes each connection. TLS and connection reuse are outside this test.
The credential store supplies only test data.

The test composes the actual `clippingSync::run`, stateless native facade and
installed Rust App service with an in-memory physical volume. It covers both C3
and S3 preprocessor branches. The host store uses the C3 capacity; these tests do
not claim S3 target layout or device verification.

The C3 case holds a native RenderLock and the real BuildScratch loan across the
whole sync transaction. Storage and HTTP hooks require both to remain active.
The shared non-recursive host mutex asserts on same-task reacquisition; the
pre-fix witness fails there before I/O. Success, maximum-length upload/remote
apply, probe failure, upload failure, truncated/oversized responses, allocation
failure and missing loan retain the existing outcome and release assertions.

Direct facade cases require zero additional lock operations under an outer guard
and exactly one take/give for each unlocked mutation. Metadata, text, journal,
move and delete retain their storage/metadata contracts without acquiring that
guard. A second thread observes another task's ownership as false, reaches the
actual mutex acquisition, and completes only after the holder releases it; the
proof uses an acquisition rendezvous, not a timeout.

The private `outer_lock.h` implements the production RenderLock interface with a
host mutex and uses BuildScratch lend/reclaim. It allocates no firmware storage
and changes no production RenderLock, framebuffer loan or task behavior.
