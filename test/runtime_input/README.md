# Shipping input composition

`runtime_input_native` extracts the production HAL poll and J5D mapped-query methods
and reader service callbacks. Deterministic hardware stubs check raw poll versus
edge-update ordering, explicit Home actions, remote short circuits, long-press
release suppression and the raw tilt-state return. Native reference code
uses the parent phases and queries.

`runtime_input_shipping` compiles the production Rust input adapters and HAL
policy without `app-test`. It checks one poll, edge update before feedback,
`input_polled` before long-press reset, the following mapped snapshot, deferred
Home delivery without replaying feedback, live queries through the cached table
address, and one-time tilt consumption. Its reduced App/ABI and hardware leaves
are test doubles; complete firmware ABI/layout and native bindings are separate
build checks. These tests do not measure physical debounce timing, SDK thread
behavior, or other boards' haptic continuations.

Run both through CTest, or run `python3 test/runtime_input/native.py` and
`cargo test --offline --manifest-path test/runtime_input/Cargo.toml`.

`runtime_input_mapping` compares J5D (932e8e317) with the working tree.
The parent directory contains its manager, navigator, snapshot template,
reader helpers and the mappedSnapshot body from main.cpp. Each side starts
fresh. The digest includes ordered GPIO probes and named frame fields,
excluding padding. The six snapshot combinations cover driver, transfer,
Home sampling, physical remap and both dispatch paths. The test drives
the two owner calls around a popup boundary directly. It stubs the touch
classifier, clock and physical contacts. It does not simulate a display,
debouncing, or task scheduling. The four mutations exercise loss of a
second suppressed edge, early or late threshold, remap priority and stale
remote input. Run with `python3 test/runtime_input/mapping.py`.
