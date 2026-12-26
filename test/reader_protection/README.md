# Reader protection checks

`reader_protection_parity` builds the shipping Rust protection module with a
host-only entry point enabled by `chapter-test` (without `app-test`). It compares
the frozen native `openProtectedBook` with the Rust reader and the Epub virtual
adapter. The reference in `legacy/` uses the pinned SDK ZIP and entry stream.
The Rust path uses its own index and the same Rust inflater directly. All three
share strict SD/NVS fakes. The file callbacks come from the shipping initializer.
The native encryption-only package adapter uses the same Rust package ABI and diagnostics as PackageParser.

The test generates an EPUB with a published test key, decrypts its chapter through
all three paths, and compares complete operation/log traces, errors and bytes. It
injects failure at every SD and crypto operation and at protected-book/decryptor
allocation. Cases include missing and wrong keys, tampered wrapped records,
expired/unverified loans, unsupported schemes, malformed XML, a missing ZIP end
record, corrupt encrypted content and TXT input. A probe in the cover test checks that the
Rust temporary key's destructor overwrites all 32 bytes. No private keys or binary
fixtures are stored in this directory. OpenSSL supplies host AES; the firmware
continues to use wolfSSL.

`reader_protection_facade` runs the virtual adapter with scripted service
results. It checks the exact entry size, sink refusal, each open error and the
order of the probe, cache reclaim, scan, key installation, loan check, reads
and releases. Run it alone with `python3 facade.py /tmp/protection-facade`
from this directory.

`reader_protection_reclaim_order` derives the expected eviction set and order from
GfxRenderer's MemoryManager registrations, checks the corresponding Rust release
operations and vector feature condition, then executes the shared Rust Pressure
sequence with strict recording fakes. It also pins font-cache wiring before
reader dispatch. Adding a native sink requires updating the shared Rust path.

Run through CTest, or run `run.py --build /tmp/protection-check` and
`reclaim_order.py --build /tmp/protection-pressure`. Host generation requires
Python's standard library, OpenSSL with `pkg-config`, a C++20 compiler, and an
offline Cargo build (or a matching `--archive`). Emulator qualification
uses the same generated public-key book and provisions its key through the existing
`POST /api/book-key` endpoint; it does not alter the device secret or key format.

Allocation recovery checks fail each Rust allocation once after entry to the gate,
then restore allocation. Missing and expired keys must fail both the gate and the
actual reader load, including a book with a plain spine and protected auxiliary
entry. A generated v11 cache is verified usable on a successful load, then must
remain unopened during each refusal. The inline probe file and uncached name
lookup remove the two new allocations identified in review; wrapper failure in
the later manifest stream remains an error.

A 120-byte segmented fake models a near-4-GiB ZIP and pins rejection of a local
header sum that native 32-bit arithmetic wraps. No large binary is generated.
The frozen native gate treats a refused ZIP end-record scan buffer as a
missing manifest. The shipping gate and full reader must report a memory
failure, close the file and leave the cache unopened, even for a plain spine.
The SD failure matrix still checks the native scan-error behavior.


The extra ZIP cases exercise a stored stream, a split tag, a long comment,
and a directory with 24 extra entries and 257 extra manifest records.
The last case exceeds the initial capacity of each manifest list.
Run the separate licence comparison with `cargo test --locked -p xp-core --test lcp`
from `rust/`. It feeds the frozen SDK and the Rust licence parser the same
synthetic inputs, including every truncated prefix and single-byte mutations.
