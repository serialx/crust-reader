# Keyboard behavior oracle

Production keyboard scenes enter the Rust renderer directly. `KeyboardTarget`
uses the native entry into that same renderer for packed-pixel and band parity;
historical `app-test` owner fixtures keep their test-only scene observer. The
`ui_runtime_abi` direct-scene case checks separate physical/resource contexts,
scan/band metadata and rejection before writes. The SDK key painter is the host pixel reference.

`record.py` compiles the original keyboard state methods, URL tables,
layout-set policy and ButtonNavigator against the pinned SDK's real layouts.
Only Activity, input, time and result delivery are replaced by host leaves.
Text-point placement and rendering are excluded from this transcript runner.
`widgets.py` records the real SDK keyboard drawing operations and touch areas
with fixed host font metrics at four widths, ten languages, four pages and
button/touch configurations, plus the application's three URL layouts.
The emulator screen oracle supplies real-font pixel and caller coverage.

The split gzip transcript is one byte stream. It covers all 65,536 layout masks,
all layout keys and alternate outputs, four byte limits, UTF-8 editing, masking,
page cycling, cursor navigation, long-press thresholds and completion/cancel.
`test_oracle.py` also changes the production cursor increment to zero and checks
that the frozen transcript rejects it. The goldens were captured at ba6860d8
with SDK 61c49287 before the port.

Run `python3 test/keyboard_oracle/test_oracle.py`. For an archived source tree,
use `record.py --root PATH --out TRANSCRIPT`. The C++ side always compiles the
`I18nKeys.h` generated beside the host archive (`XP_TEST_RUST_ARCHIVE` from the
CMake build), never a copy generated into `lib/I18n`. Goldens contain synthetic
text only.

After the port, `run_diff.py BUILD_DIRECTORY` links the production Rust modules
and compares both frozen byte streams. Original method bodies are read from
`git show ba6860d8`, so the firmware contains no legacy keyboard implementation.

CTest also checks wire layout, SDK label bounds, atomic capacity failures, and
a 10 KB zero-advance field. `KeyboardTarget` compares the Rust key painter and
App text path with the frozen SDK call on every layout, shift and symbol
layer, selected and unselected, in all four orientations. It also extracts
the original field renderer. It compares normal, full-field and
long entries across four orientations, text/password/URL modes and cursor modes,
and compares full-frame rendering with guarded 16-row bands. `KeyboardAllocation`
extracts the frozen pre-owner allocation, update/retry and view-build methods;
injected failures verify unchanged text/cursor, one log per failed held edit,
no allocation under the model lock, and no published partial scene when paint
scratch fails.
It also checks that touch queries use the painted layout until the next frame
is published, and that ordinary password key taps allocate no cursor scratch.
Compact row resources use the same Rust geometry walker as the expanded golden
commands; the target test paints those rows with the Rust key painter.
Run all keyboard checks with `ctest --test-dir build/test -R keyboard_ --output-on-failure`.

`KeyboardTouch` compares 16,384 deterministic input frames directly with the
pinned SDK TouchHoldRouter, including press/release priority, alternate keys,
350/900 ms holds, slides, release slop, canceled swipes and timer wrap.

`keyboard_mapping` extracts the live application table, SDK callbacks and painter
font choice, and the frozen pre-owner start/next wrapper baseline. It checks both
the pinned SDK IDs and deliberately permuted IDs against the real layout tables.

`keyboard_routed_input` compares the original C++ with frozen pre-owner
orchestration over the live Rust model through text bytes, cursor and returned
results. Its 73 matching real-layout cases cover pending shift/language/URL
changes, masked multi-byte and RTL field taps, and contacts spanning publication.
It also checks the active key used for painting.
Glyph advances are fixed host leaves; bidi is real, and native-font pixels remain
covered by `KeyboardTarget`. The original stale-key fallback after a field tap
and a second release without a new press is preserved explicitly; a fresh
off-target press/release must clear it. No frozen golden is changed.

Two cases hold Enter or the URL key across a switch from 44 letters-page
keys to 13 snippet keys. On release in a gap, both the SDK and Rust ignore
the old index, clear contact and keep the snippets open with unchanged text
and cursor position.

Run the production-owner checks with:

```sh
cargo test --manifest-path rust/Cargo.toml -p xp-ui --lib keyboard::owner
```

They exercise every scene-capacity failure and retry, allocate-before-release
ordering, edit failure, password scratch, held input suppression, stale contacts
and owned result cleanup. The painter witnesses require the native 10 row layouts
and 8 resource validations per five-row frame on open and press. They reject
stale generations and out-of-range commands without relying on prevalidation.
The physical leaves use fixed metrics; `KeyboardTarget` supplies the
complementary real-font/strip witness.

The real-App composition in `rust/crates/xp-ffi/src/app/keyboard_tests.rs` checks
active StableOwner installation, native projection, owned Rust-parent results,
allocation failure and drop-once ordering. Contact-publication regressions in
`rust/crates/xp-ui/src/keyboard/owner/tests.rs` also exercise the production owner.
These are the active ownership witnesses. The frozen allocation, routed-input
and rejection suites remain baseline checks of prior orchestration over the live
Rust model.

The twelve retired control wrappers are enabled only for host tests through
`legacy-keyboard-oracles`; their declarations live in `legacy_keyboard_wire.h`.
They are absent from the production ABI. The native layout picker still uses
`xp_ui_keyboard_enabled`. `keyboard_parent_stack` exercises failed parent-stack
reservation with the real Application, StableOwner and keyboard shell, then retry.

The pre-owner allocation/reconciliation and layout-set inputs are frozen as named
`.txt` data in `native_oracle/`, with revision, SDK, hash, byte count, consumer and
retirement condition in `manifest.json`. The extraction scripts read this data;
no snapshot is a firmware source or header include. `keyboard_native_sources`
checks hashes and consumers. The historical ba6860d8/61c49287 expected transcripts
are unchanged. Delete a snapshot when its named comparison no longer uses it.
