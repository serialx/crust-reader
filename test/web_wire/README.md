# Host transport comparison

The [production transport](../../rust/crates/xp-core/src/web_wire/mod.rs) uses
`httparse` and `embedded-websocket`. The [historical W1 parser](../../rust/crates/xp-core/tests/web_wire/mod.rs)
stays in the test tree for comparison.
Cargo exercises its invariants with the ordinary xp-core tests. The differential run additionally needs the
pinned PlatformIO packages, the [frozen server sources](legacy/README.md) and generated assets, and the
CMake target xp_ffi_host_build for the DAV and page owners.

From the checkout root, set HOST to the configured test build directory, OUT to a private scratch directory
and PLATFORMIO_PACKAGES_DIR to the packages used by that build. Use the matching Rust toolchain.

```sh
(cd rust && cargo test --locked -p xp-core --test web_wire)
cmake --build "$HOST" --target xp_ffi_host_build xp_test_web_assets --parallel 2
python3 -B test/web_wire/run.py "$OUT" "$PLATFORMIO_PACKAGES_DIR" \
    "$HOST/xp-ffi-host-target/$(rustc -vV | sed -n 's/^host: //p')/release/libxp_ffi.a"
```

The runner builds local executables under OUT. It opens no sockets. Each input carries the same TCP batch
boundary to both readers. Selected inputs run once per possible split. The fake clock covers acceptance,
delayed POST data, incomplete frames and idle expiry. A write quota models a short HTTP send.

[build.py](build.py) extracts the patched Arduino parser and the WebServer pump and writer methods,
including the two flash send methods. It binds WebDAVHandler.cpp to the web jobs fake storage.
The static pages use the generated firmware assets and xp_web_page. The other routes use probes at
the dispatch boundary. The existing web server and job suites cover their application logic.
The WebSocket side compiles the library server and framing sources with a fake listener and portable
SHA-1. Its callback emits a fixed progress message on binary input.

[run.py](run.py) checks the complete callback transcript, wire bytes and final socket disposition.
The native HTTP side also emits application response operations. The Rust writer gets those operations
as input, including the unframed body blocks. It constructs its own status line, headers, chunk lengths,
delimiters and termination. This tests the transport independently of the handlers. It does not run a
second filesystem transaction or establish radio timing.

The pending-limit cases explicitly check both outcomes. Arduino dispatches them and the bounded
session closes without dispatch. They are excluded from matching counts.

## Session comparison

Run the W1 comparison above first. With the same paths and a completed host build
(including generated web assets and ArduinoJson), run the following commands.

```sh
(cd rust && cargo test --locked -p xp-core --test web_session -- --nocapture)
python3 -B test/web_wire/session.py "$OUT" "$PLATFORMIO_PACKAGES_DIR" \
    "$HOST/xp-ffi-host-target/$(rustc -vV | sed -n 's/^host: //p')/release/libxp_ffi.a"
```

[session.py](session.py) replays split reads, write quotas, disconnects and clock
steps through the native transports and [the session](../../rust/crates/xp-core/src/web_wire/session.rs).
It compares application events, status, body, close and timing. Malformed and
over-limit cases must close without final dispatch. A streamed upload can start
before a bad delimiter arrives, so the probe also checks abort and file cleanup.
[Replay.h](Replay.h) runs distinct event transcripts through the existing host
handlers twice with fresh fake storage. The Cargo test counts allocations and
fails each allocation in turn without counting the transcript recorder.

Both runners also invoke [production.py](production.py). It exercises the production
route handlers with the device leaves supplied by [Production.cpp](Production.cpp)
and [resources.rs](resources.rs). The comparison checks reply status, decoded
bodies, headers, WebSocket events and file effects against the frozen dispatcher.
It checks short writes and verifies cleanup after a broken upload or disconnect.
The session runner compares the typed relay with the original block framing for
empty, single and multiple blocks, a failed write and a disconnected client.

The [unlinked probe](c3.rs) uses the concrete [socket adapter](../../rust/crates/xp-ffi/src/web/lwip.rs).
After a default build, measure its frames with the matching Rust toolchain.

```sh
lib="$PWD/.pio/build/default/rust/riscv32imc-unknown-none-elf/release/deps"
(cd rust && RUSTC_BOOTSTRAP=1 rustc --crate-name estimate --edition=2021 \
    --target riscv32imc-unknown-none-elf -Copt-level=z -Cpanic=abort \
    --emit=obj -Zemit-stack-sizes --crate-type=lib -L dependency="$lib" \
    --extern core=$(ls "$lib"/libcore-*.rlib) --extern alloc=$(ls "$lib"/liballoc-*.rlib) \
    --extern xp_core=$(ls -t "$lib"/libxp_core-*.rlib | head -1) \
    ../test/web_wire/c3.rs -o "$OUT/estimate.o")
llvm-readelf -C --stack-sizes "$OUT/estimate.o"
```
