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

Settings tests run the table and the migrations in Rust over the live
`CrossPointSettings`, with both home-button capability values. The golden file
was captured with a short list of settings, so these cases compare the values
of those keys only. `Save.cpp` compares complete files.
[`test/settings_table`](../settings_table/README.md) compares the table for
every board.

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

The separate `Save.cpp` oracle uses a synthetic board with every option that can
exist together. It compares settings and KOReader bytes and
storage calls against `settings-parent.json` from `d2d3e5f7`. To reproduce it,
use the parent source and its app-test archive with `--source` and
`--record-settings-parent`. The fixture is written under `--build`. The
candidate also injects append and write failures.

`load-parent.json.gz` holds what loading does with 7,192 small files: every key
of the board, and the old keys, each with 37 values, plus the rules that read
two keys. It was recorded from `6d07ff598` in the same way, with `Save.cpp`,
`save.py` and `xp_settings_table.h` copied into the parent source. Each row has
the result, the log lines, whether the file was written again, a hash of the
file that a save writes afterwards, and the values that differ from the defaults.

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
