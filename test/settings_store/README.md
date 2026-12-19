# Persistence compatibility oracle

The golden file was captured from CrossPoint `539ebafc` before the Rust port.
The state cases use upstream `d663dcc6f` with the same ArduinoJson and storage
stubs. They cover legacy ring files, the four packed cycle words and invalid
JSON values. The upstream store also wrote
`test/reader_persistence/upstream-sleep-state.json` through `saveToFile()`.
`run.py` compiles the actual store implementations with a memory filesystem,
a fixed synthetic device key, and the installed mbedTLS base64 implementation.
No private credentials, books, or device files are used.

The 2,566 cases cover JSON truncations and mutations, legacy settings, invalid
credential lengths/checksums, token limits, mutation/write sequences with failed
writes, buffered reads/writes/seeks, JSON allocation failures, and buffer allocation
failure fallback. They compare serialized bytes, state, diagnostic text, storage
call order, and the JSON
allocator's allocation sequence and peak during store serialization.

Settings tests use a fixed descriptor list containing each persistence metadata
shape. They compile the actual settings migrations and BLE JSON helpers, with both
home-button capability values. Full board-specific SettingsList and settings-screen coverage must run in the
firmware/O2 checks; these synthetic descriptors do not replace them.

The `opds-credentials` and `lcp-device` modes compare the stores the OPDS
browser writes. `settings/browser.rs` (compiled for app-test) and
`src/OpdsBrowserStores.cpp` write the token, LCP passphrase and device
identity files over the native vectors. `OPDS_TOKENS.put`,
`LCP_PASSPHRASES.put` and `LcpDeviceStore` write them natively. Both start
from the same seed files. After every write the run compares the files,
storage calls, result, read-back and in-memory rows, with and without a
failing SD write. Device loads also cover missing, empty and malformed
files. `test/opds_client/compare.py --store-oracle` replays the token
writes of each OPDS client case through the same mode.

The separate `Save.cpp` oracle uses the production base list with synthetic
button and touch capabilities. It compares settings and KOReader bytes and
storage calls against `settings-parent.json` from `d2d3e5f7`. To reproduce it,
use the parent source and its app-test archive with `--source` and
`--record-settings-parent`. The fixture is written under `--build`. The
candidate also checks every descriptor capacity through 96 and injects
append and write failures.

The runner links the generated translation unit and exported language metadata;
it does not parse generated C++ definitions. After the i18n port, the Rust archive
supplies the same metadata symbols. A private ArduinoJson copy counts linked-list
advances during token and Wi-Fi loads with 256–4,096 rejected rows before a valid
row. The linear operation bound catches repeated indexed traversal independently
of host timing. `scaling-golden.json.gz`, captured from the original C++ with
`--record-scaling`, also checks saved bytes, diagnostics and JSON allocation traces
for those 15 inputs; the scaling corpus is independent of the sleep state cases.

CMake resolves ArduinoJson itself (pinned in
`test/cmake/xp_test_arduinojson.cmake`; override with `XP_TEST_ARDUINOJSON_SRC`)
and registers `settings_store_oracle` when it also finds mbedTLS sources. Set
`STORE_TEST_MBEDTLS` to an mbedtls checkout if it is outside the PlatformIO
package directory. The runner includes the `I18nKeys.h` generated beside the
archive it links, so the store facades and the archive always share one `StrId`
numbering.

For a standalone run:

```sh
cargo build --manifest-path rust/Cargo.toml -p xp-ffi --release --locked --features app-test,sd-font-catalog
python3 test/settings_store/run.py \
  --build build/settings-oracle \
  --arduinojson /path/to/ArduinoJson/src \
  --mbedtls "$HOME/.platformio/packages/framework-espidf/components/mbedtls/mbedtls" \
  --archive rust/target/release/libxp_ffi.a
```

`--source` can select an exported original checkout for a differential run.
`--record` is for capturing that original implementation only; do not regenerate
the golden file from the implementation under test. A one-bit change to the old
CRC polynomial is detected in the Wi-Fi fixture and in the obfuscation cases.
