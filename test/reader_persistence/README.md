# Reader persistence checks

`reader_persistence_order` compiles the shipping Rust progress, storage-read and
time orchestration against strict physical fakes. It checks persisted progress
bytes and events for open, short-write, close, remove and rename failures;
borrowed read lifetime; and clock-floor/sync save ordering.

`reader_store_parity` compiles the shipping Rust recents/state module and the
existing native stores with ArduinoJson. It runs 54 paired sequences: normal
writes and failure at each of 26 serialized write calls, with directory creation
succeeding or failing. Every pair compares file bytes, row/state contents and
ordered storage/log events after each operation. The workload includes pruning,
reordering, the ten-book limit, missing removal, close state, and finished-book
path and cover replacement. Native obfuscation fails the test if reached.

The same test runs the Rust sleep driver and native entry against fake power,
radio, activity, frame and storage services. It checks the order through the
terminal sleep call, compares state writes to the native save and reloads
the file after success, failed append and failed write.

The store runner also extracts both sleep image path policies and the
directory selector from SleepActivity.cpp. It compares the native code and
the prepared Rust selector against one scripted filesystem. Each pair checks
random draws, scans, PNG seeks and reads, closes, allocation requests for the
name and map, paint attempts, delays, cycle words and actual state file bytes.
The BMP parser and painters are fakes. The test stops at the request for a
fallback. The xp-ui sleep_entry test checks the resulting refresh order.
Keep the native reference before removing the shipping selector.

The reader lifecycle suite retains its historical `app-test` recents/time
facades for its existing scenario oracles. These tests separately exercise the
shipping one-way store primitives and direct Rust service calls.

Run both through CTest, or run the progress/time tests with
`cargo test --offline --manifest-path test/reader_persistence/Cargo.toml`.
The store runner accepts the repository's configured ArduinoJson include path;
CTest supplies it from `FETCHCONTENT_SOURCE_DIR_ARDUINOJSON`.
