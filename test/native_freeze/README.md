# Native owner transcripts

The reference files under frozen are J5D (49353873c). They are deliberately
independent of the live source. Keep them fixed when replacing a native path.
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
owners from frozen/dict (DICT1R 404bacb25) under private entry names. Both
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
  ASan quarantines freed allocations and fills them with 0xdd. Page release
  records the bytes and poisons the arena. Check moved ownership, release,
  and first divergence on changed order, sample, title, clear or append.

When landing a Rust port, keep the old entry points and their support code
in the reference binary only. A source extraction failure or crash is a
test failure. A planted difference must compile, run and produce a mismatch.

### Registry and Settings

The extra R cases link a second copy of the Settings list, selection check and
registry into each probe. The frozen extracts are from READERS (f087d21b9).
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
