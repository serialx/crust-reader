# Reader wire and crypto fixtures

Run from the repository root on macOS with the pinned SDK, Rust host
toolchain, CMake, Ninja, Go (standard library only), OpenSSL 3 or newer with
the legacy provider, and CPython 3.11+ with cryptography 40+. The default
build must already have populated the patched Arduino-wolfSSL 5.7.2 sources.
For a separate build tree pass `-DPIO=/path/to/.pio`. The IDF mbedTLS source
defaults to the PlatformIO package path in [CMakeLists.txt](CMakeLists.txt)
and can be set with `-DMBED=/path/to/mbedtls`.

```sh
export RUSTC_BOOTSTRAP=1 CARGO_BUILD_JOBS=3 CARGO_NET_OFFLINE=true
build=build/tls-wire
cmake -S test/tls_wire -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build "$build" -j3
python=~/.platformio/penv/bin/python
"$python" -B test/tls_wire/run.py "$build/probe" http
"$python" -B test/tls_wire/run.py "$build/probe" tls --info "$build/hello.json"
"$python" -B test/tls_wire/run.py "$build/probe" crypto
```

Omit the suite name to run all three. A replacement can change the native
target or supply another probe with the same arguments, output and crypto
fixture files as [Probe.cpp](Probe.cpp) and [Crypto.cpp](Crypto.cpp).
Keep the `large` server beside it. Run without `--record` to check parity.
For an intentional new baseline only, `--record --goldens DIR` writes HTTP
and TLS observations to an existing directory.

* **HTTP** matches [http.json](http.json) exactly. Each scenario lists
  `[connection number, transport, wire index]` for each request, followed by
  client results and delivered bytes. Encode each wire/N string as Latin-1
  to recover every byte including CRLF. There are no masks. The version
  suffix is fixed to `wire`, identities, session times and bodies are
  synthetic. [WiFiClient.h](host/WiFiClient.h) dials only 127.0.0.1 on a
  runtime port, preserving the logical host and port. In stall cases only,
  the host clock advances 61 seconds at 600 ms. No elapsed time is compared.
* **TLS** matches [server outcomes](tls.json) and checks complete payloads.
  [Hello fields and sessions](hello.json) are informational. Sessions list
  version, cipher and reuse flag. Record lengths exclude the five-byte header.
  Ciphers, versions selected on dual-version servers and extension order can differ.
  [server.py](server.py) generates temporary self-signed certificates,
  uses OpenSSL for capped records and hands one accepted socket to
  [Go](large.go) for full-size records. The retry server rejects any hello
  offering TLS 1.3. The P-256 server limits key exchange to that group.
  Client random, session IDs and public key bytes are omitted.
* **Crypto** uses [independent answers](vectors.py) and the
  [public book generator](../reader_protection/generate.py). Match plaintext,
  authenticated records, hashes, deterministic signatures and DER encodings.
  Fresh keys and randomized padding may differ. The test checks their format
  and use. The device secret and BookKey IV are ascending bytes from zero.
  No secret from a device, release key or external service is used.

[Inventory](Inventory.md) maps callers to source lines. The host compiles
the SDK client and current Rust and C++ request code to exercise actual
framing, redirects, retries, and handshakes on local sockets.
[Private callbacks](extract.py) are compiled from source. Activity inputs
and sinks are synthetic. This suite does not test UI orchestration, browser
RPC serialization, live enrollment, flash writes, DNS, radio, ESP entropy,
accelerators, device heap, fragmentation, stack depth or real-time latency.
