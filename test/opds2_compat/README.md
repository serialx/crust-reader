# OPDS 2 JSON compatibility

Run these commands from the repository root with an initialized SDK, Python 3,
a C++17 compiler, host Expat and the repository Rust toolchain.

```sh
export RUSTC_BOOTSTRAP=1
python3 test/opds2_compat/oracle.py
(cd rust && cargo test --locked -p xp-core --lib opds::json)
test/opds2_compat/alloc.sh > "${TMPDIR:-/tmp}/opds-memory.csv"
```

The first command checks the pinned SDK against the saved baseline. The second
runs all three Rust consumers on the same bytes. The last runs the allocation
probe in its own process. Redirect the CSV outside the worktree when saving it.

The fixtures adapt the [OPDS 2.0 navigation, publications and search examples](https://specs.opds.io/opds-2.0)
and use synthetic catalog data for loans, purchases, LCP media types and error
cases. No HTTP request or license processing is involved. The corpus includes
every prefix of a grouped feed, a standalone loan document and a surrogate pair
inside a title. Each input runs with chunks of 1, 7, 31, 1024 and 2048 bytes
and in one write.

The oracle links the SDK feed parser, reservation functions and JSON tokenizer.
The host heap stub scales free blocks by the host row size so the SDK can
admit the same number of rows as the 228-byte C3 model. For publication detail
and indirect downloads the oracle uses the public functions on whole documents.
Split writes exercise the same internal callbacks by including the SDK source
in the test translation unit. All schedules must agree before capture.

Each saved record contains an input SHA-256, the public results in field order
and the original host feed heap peak. Strings use hex so malformed UTF-8 and
embedded zero bytes survive. Error cases retain any partial output. The
`--capture` option refuses to overwrite the baseline.

Heap counts are requested bytes excluding input, inline parser state and
allocator metadata. SDK counts come from host C++ allocation calls at capture
time and depend on the standard library. Only the results and input hashes
are portable assertions. The Rust probe counts old and new allocations together
during growth. Arena reservation includes page capacity and the page vector.
It fails each allocation in turn, checks the returned error and checks for
zero live bytes after drop.
