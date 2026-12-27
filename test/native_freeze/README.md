# Native owner transcripts

Unless a row names a later revision, the reference files under `frozen` are
from J5D (295a04002). They are independent of the live source. Keep them
fixed when replacing a native path.
The runner builds separate programs, feeds them the same cases, and compares
the complete output, including binary data in hex. No reference is taken from
the current worktree during a run. The extractor uses names and declaration
boundaries. A removed boundary requires wiring the new implementation into
the candidate before the port lands.

## DictionaryNativeFreeze

Run from the repository root with a C++20 compiler with AddressSanitizer.

    python3 test/native_freeze/freeze.py dict --build build/dict-freeze

An optional --archive selects an existing notes-test,sd-font-catalog host
archive. The default builds one separately. The reference builds its own D2 Rust
owners from frozen/dict (DICT1R cd67ad215) under private entry names. Both
programs share the search and compression algorithms and vocabulary writer.
The transcript covers stale source lengths, repeated opens and replacement
or append on the same plain and compressed output. Keep the host archive's
adjacent deps directory for the shared codecs. Keep dictionary_engine, notes, reader_definition_owner and
dictionary_ui for independent Rust policy, navigation and painter checks.

* R freezes discovery, sorting and resolution for D1. The same simulated card
  gives stable enumeration, including byte ties, independently of disk case.
* L freezes the D2 dictionary descriptors, lookup, sample files and output
  loans. The fixture generator uses only the public UI Oracle and synthetic
  in-memory data. A sweep visits each fallible attempt on the normal path of
  the small registry, plural alias, compressed lookup, HTML normalization and
  nested session. The fake logs exact read bytes, attempted writes, short
  writes, handle IDs, live handles at yields and surviving output files.
  C++ fallible factories and Rust heap requests are distinct attempts.
* T drives the D2–D4 native lifecycle in the caller's order, including the
  real vocabulary writer with deterministic clock and ID, payload transfer,
  candidate failure and relookup on Back. It also exercises page capacity,
  normalized HTML, language breaks, inline and popup metrics. It uses a
  minimal Page with the real trailing arena contract. It scripts navigation
  at the native boundary. It does not parse a whole chapter or drive buttons.
  A test deleter records the watched text release. Page destructors record
  live bytes and release order. Check moved ownership, release,
  and first divergence on changed order, sample, title, clear or append.

The D3 extracts in `frozen/dict/page-*.inc` are from the J5H merge 5226332b6.
The page-storage cases link the three production storage leaves and the
Rust append and validation code from each side. They feed one encoded rule
per page to the shared decoder. The host records reserve sizes, allocation
sizes, visible offsets, private validation, exposure and release order.
It tries zero, 64 and 65 pages and sweeps refusals through nested lookup
and Back with three and 64 pages. A nested request for 65 pages must also
fail. On each failure the previous slot keeps its page count and offsets.
The three planted changes expose a slot before validation, reserve twice
and reverse the selection and current page drops. The probe uses a minimal
host Page. It checks the trailing allocation against that type's size.

When landing a Rust port, keep the old entry points and their support code
in the reference binary only. A source extraction failure or crash is a
test failure. A planted difference must compile, run and produce a mismatch.

### Registry and Settings

The extra R cases link a second copy of the Settings list, selection check and
registry into each probe. The frozen extracts are from READERS (f99674215).
The host allocator and the two card roots are shared with the original R
cases. Compare emitted names and stems, owned rows and capacity, the 128
stored bytes, displayed index and availability after deletion and rename.
The folder allocation can fail before the scan. Each fallible path request
and card operation in a short scan is also refused in turn.

For Settings only, the reference substitutes the board permutation for the
host standard library. In the READERS default ELF the 48-byte entry sort
at 42096650 uses twice floor(log2 n), the 768-byte cutoff at 42096502,
median of second, middle and last at 420965a8, the inward partition at
420965e0, heap adjustment at 42096042 and strict insertion at 42096246.
These match the Files replay in ../files1/order.h. Rows.h replays it on
pointers to the original names and copies the corresponding *whole* rows.
Cases at 8, 9, 15, 16, 17 and 33 entries cover growth and both sides of the
cutoff. The original host discovery transcript remains a separate check.

## ReaderNativeFreeze

Use the repository host build, pinned Rust 1.99.1 and the pinned FreeInk SDK.
Here `host` is an already configured CMake test directory. Building the host
archive once also supplies matching xp-core and xp-ui dependencies.

    export RUSTUP_TOOLCHAIN=1.99.1 RUSTC_BOOTSTRAP=1 CARGO_BUILD_JOBS=4
    cmake --build "$host" --target xp_ffi_host_build --parallel 4
    ctest --test-dir "$host" -R '^ReaderNativeFreeze$' -V --no-tests=error

The direct command uses the same app-test and sd-font-catalog archive.

    python3 test/native_freeze/freeze.py reader --build "$host/native-freeze" \
      --archive "$host/xp-ffi-host-target/$(rustc -vV | awk '/^host:/{print $2}')/release/libxp_ffi.a"

The frozen sources come from J5D at 295a04002, unchanged in the dictionary
parent d85ab1fac. Only the selected declarations are copied. The fixture
opens private state, omits target pointer-size assertions and limits the
text settings switch to constructing and releasing storage. Both programs
mark logical clears and transfers in temporary copies. Each host allocation
under observation gets a sequence number. Releases use that number. The
transcript compares requests within a run and never records addresses.
The reference stays fixed when the candidate moves to Rust.

* **M** exercises selection, sync and account layouts, Files flags and
  labels, XTC status and chapters, and boot dimensions. Five synthetic
  themes, four orientations and independent touch, icon and extension flags
  drive the native samplers. The candidate links reader_layout.rs as a
  host object. The fixture supplies the synthetic scale and list values
  to the shipping projection and list helper. Match the fixture's stored
  theme names to the firmware ordinals before the XTC footer switch.
  A wrong installed kind must change the list gap even if the stored
  choice is valid. The trace includes refresh-only requests and
  the bytes of each layout field, excluding compiler padding. The faults
  shift a header and skip, repeat or delay a refresh.
* **P** exercises the EPUB popup leaves, resident option table, selection
  masks, Files and Library choices and the settings owners. The real SDK
  interaction buffer and Rust host painter produce hit generations, text
  commands, labels and lossless runs of the geometry plane. Each side
  runs all clients in one process. Clients.h drives the native boundary
  with synthetic requests for the reader and More menus, both text editors,
  load and clock errors, bookmarks, clippings, selection, KOReader, Settings,
  catalogue, Files and Library. It records immediate and deferred choices.
  The fixture ends at the action returned to the client. It does not run
  storage writes, network requests or the clients' full activity loops.
  The candidate uses the INPUT2 resolver on a synthetic button frame.
  The live painter accepts a saved view through the same callback adapter
  on both sides. Saved.h makes the independent C++ reference. The candidate
  links the copy and release from saved.rs with traced allocation and native
  label loans. Replay follows a change of labels, selection and orientation
  with a swipe still pending. Each replacement allocation can fail while a
  previous picture is retained. Other sweeps cover placement and destruction.
  The faults shift a hit, scroll an older viewport, confirm before closing,
  publish twice, reverse the two releases, omit a dismissal and add an input.
* **U** pairs the J5D native catalogue and its J5I parser
  (`catalogue/reference.rs`, from `51ac1e18b`) with the current Rust
  manifest parser, catalogue banks and view. Both use the same generated
  manifests and fake file. The live side extracts the shipping native file
  operations. The comparison covers reads, close and removal, packed strings,
  files, families, membership, row order, label bytes, repeated row loans,
  both All predicates and status changes. The planted faults change an All
  index, skip or delay a status change, clear twice, reverse the final bank
  releases and supply a block after a fatal refusal.

`catalogue_check.py` maps native requests to Rust banks in `BANKS`. It
checks request numbers, sites and sizes, using element counts for the two
host-dependent row banks. A zero-file array maps to a one-byte sentinel.
Label growth requests match byte for byte. Every normal release must refer
to a live allocation. Bank releases stay ordered. Individual string releases
can move because C++ assignment can reuse capacity across rebuilds and
Rust clears the label vector. A failed two-bank allocation has no readable
catalogue, so the test only checks ownership of the surviving half.

The two native reserve sweeps supply every refusal ordinal. Each runs in
its own live process. The first two allocations can return errors. For
throwing vector and string growth, compare the prefix through the refusal,
then require the allocation-error hook, its exact request ID and bank, and
exit 86 as in `test/ui_updates/trace/verify.py`. Native exception cleanup
has no counterpart after the Rust process terminates. On the mini this
gives 109 file schedules, two successful sweeps and 34 reserve refusals.
The count of string requests can depend on the host standard library.
