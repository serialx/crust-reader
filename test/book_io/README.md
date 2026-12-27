# EPUB lifecycle oracle

This suite builds the production Epub, package/cache, CSS and ZIP implementations
against a traced host filesystem. Goldens record the original Epub implementation
at `0b70268b`, using a historical source export for the later extensions. It records return values, metadata, spine and TOC entries,
progress, exact logs, file operation order and every remaining cache byte.

Run `cmake -S test -B build/test`, `cmake --build build/test`, then
`ctest --test-dir build/test -R BookIoGolden --output-on-failure`. The full host
suite also includes the TXT, XTC, key, helper and callback tests in this directory.
EPUB uses `epub-stubs`; the format tests use `stubs` and `txt-stubs` to preserve
their separate filesystem and diagnostic traces. `run.py --record` is only for approved baseline captures.
The optional CMake `BOOK_IO_EPUB_SOURCE` path supports a historical source export
or a deliberately changed source for checking oracle sensitivity.

Cases include repository EPUBs, a deterministic synthetic book, every truncation
of that ZIP, and an individually failed open/read/write/seek at every step of the
synthetic lifecycle. The sequence covers cold load, metadata-only and sync reads,
warm load, skipped CSS and rebuilding a deleted CSS cache. Failure is injected
once; cleanup and subsequent opens remain observable.

Limitations: the host uses native size_t and std::hash, not the C3 ABI. Device
cache-directory names and float behavior need firmware parity checks. Protection and image conversion use scripted leaves; TXT is inert in this suite; their own
suites and emulator workloads remain necessary. The oracle records no-throw C++ allocation sizes and individually fails them;
it does not intercept ordinary string allocations or emulate mutex contention. Goldens contain only public inputs.

The host target uses `-ftrivial-auto-var-init=zero`: the baseline cache reader
uses unchecked `readPod`/`readString` calls, and a failed read otherwise leaves
stack values undefined. This makes those captures repeatable; it does not fix
the firmware or establish a contract for its undefined failure behavior. The
first observed case was the version diagnostic at
`0b70268b:BookMetadataCache.cpp:322-325`.

The extended baseline capture covers cover/thumbnail orchestration with JPG, PNG,
GIF and unsupported formats, duplicate CSS paths/content, and scripted protected
reads (size mismatch, allocation overflow/failure, key/decrypt failure and short
output). Converter stand-ins record configuration and emit deterministic bytes;
existing real decoder goldens remain the pixel contract. The 2,493 cases include 1,296 individually failed HAL operations. Golden shards
are each smaller than 1 MB. The final allocation and directory extensions were
captured from exported `0b70268b` Epub source and header after implementation
started, never from the candidate.

Failed ZIP data seeks now use a rejection assertion instead of the inherited
ignored-seek golden: the trace through the fault must match, and no archive read
or decompressed output may occur before a new seek/open. Healthy cases and other
faults retain their full golden comparisons. `reader_harden` additionally traps
any extraction callback after that failure in both native extraction APIs.

## Book allocation failures

Run `ctest --test-dir build/test -R '^BookAllocationOracle$' --output-on-failure`
after building the host suite. The test uses its app archive. The TXT stream
and two generated 16×17 XTC books each run once normally, then once per
allocation request with just that request refused. Indices start at zero
within each full fixture run.

`allocation-golden.json.gz` records the ordered requested sizes (including
the refused size), peak, largest successful request and retained bytes.
The outcomes field records one success bit per TXT stream or three per
XTC image case in load, cover and thumbnail order. SHA-256 covers stdout (results, I/O and output bytes) and diagnostics
separately. The diagnostic comparison replaces the host-specific XTC
directory hash with the same placeholder used by the filesystem trace.
The hooks cover nothrow C++ and the Rust heap and asset adapters. Ordinary
STL allocations and device memory are outside this check.

The baseline is the current implementation at `c6baa93ab`. To deliberately
replace it after reviewing a behavior change, run
`python3 test/book_io/allocation_oracle.py build/test/reader-archives/app/libxp_ffi_app.a --capture`.
