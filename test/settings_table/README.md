# Settings table

`golden.txt` holds the list of all settings as the C++ table printed it at
revision `6d07ff598`, the parent of the unit that moved the table to Rust. For
each row it has the name, key, group, kind, choices, limits, field offset and
flags, and what each choice stores. It has the four lists: loading and saving
(`store`), the settings screens (`screen`) and the settings web page (`web`,
`shown`, `set`).

The downstream Rust test `settings_schema.rs` checks the table and ordered
lists against these rows. `run.py` builds today's SettingsBoard.cpp for every
profile and checks its capability bits against the same board words.

Web.cpp exercises the server with a deterministic sequence of GET and POST
requests, including refusal of a font allocation. The SHA-256 for each board
covers each response (decimal length, colon, then bytes), sync and save events,
the full 704-byte field span after each request, and the summary line. These
were captured with the two implementations agreeing on every request before
retiring the older implementation. To diagnose a difference, compare the
test output streams for the same board at the two revisions.

Do not record `golden.txt` again to make a test pass. A new or changed setting
is a deliberate change: say so in the task, and change the expected text by
hand together with the table.

The first block in post-bounds.txt maps each build to the pages tested
in order, starting at page zero. Each blank-line-separated page contains
the key, kind, minimum, maximum (option count for a choice), and string
capacity. These are inputs from the parent generator at 13a25cc27.
Using the live key list instead would omit explicit POST probes for
hidden clock, plugin and board settings.