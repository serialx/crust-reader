# Settings table

`golden.txt` holds the list of all settings as the C++ table printed it at
revision `6d07ff598`, the parent of the unit that moved the table to Rust. For
each row it has the name, key, group, kind, choices, limits, field offset and
flags, and what each choice stores. It has the four lists: loading and saving
(`store`), the settings screens (`screen`) and the settings web page (`web`,
`shown`, `set`).

- `run.py` compiles the pinned parent (`native_oracle/`) with the flags of each
  board family in `platformio.ini` and compares its output with `golden.txt`.
  It also compiles the current `src/SettingsBoard.cpp` for each family and
  compares the board facts with the numbers after each board name.
- `rust/crates/xp-ui/tests/settings_table.rs` prints the same text from the
  Rust table and compares it with the same file.
- `Web.cpp` sends the same requests to the settings web page of the pinned
  parent and to the page of the Rust table (`xp_test_web_*`): reads with and
  without a list of keys, and for each row good, bad and out-of-range values.
  It compares the whole answers, all bytes of the settings and the edits of the
  sync rows. The sync store itself is not in this test.

A line that starts with `=` is one real board. A line that starts with `+`
stands for 64 combinations of the run-time facts. Both end with a hash of the
printed list. The full text follows for five families, so a difference there
names the row.

Do not record `golden.txt` again to make a test pass. A new or changed setting
is a deliberate change: say so in the task, and change the expected text by
hand together with the table.
