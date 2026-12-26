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
archive. The default builds one separately. Both programs use the same Rust
engine and vocabulary writer. This comparison protects changes to their
native callers. Keep dictionary_engine, notes, reader_definition_owner and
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
