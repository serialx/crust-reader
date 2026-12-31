Configure with `cmake -S test -B build/test -G Ninja -DCMAKE_BUILD_TYPE=Release`.
Run `test/run_host_tests.sh` for the default host suite or `test/run_host_tests.sh full` for every lane.
The entry point accepts a lane name and an optional build directory.
Run the whole `mutation` lane once before a release or RC. At the batch tier
run only the [registrations](../.agents/rules/testing-debugging.md#code-quality)
whose owner or sensitivity harness changed since the previous confirmed
step, plus any with unknown owners. From the repository root run
`python3 test/select_mutations.py BASE HEAD` with that step as `BASE` and
the host tree configured at `HEAD` in `build/test`.
Use `historical` for reference implementations and recorders, and `exhaustive` for corpus and algorithm changes. Run the Rust workspace tests separately from `rust/` with `cargo test --locked --workspace` on the final firmware unit commit and at the join, as in CI.

The configure Python must provide Pillow for `ui_screens`. Select it with
`-DPython3_EXECUTABLE=/path/to/python-with-Pillow` and reconfigure if it
changes. Without Pillow the test fails with a configuration hint.
For a reduced local run only, configure with `-DCRUST_TEST_ALLOW_NO_PILLOW=ON`
to register `ui_theme_repeats` when Pillow is missing. This omits the
rest of the UI tool tests. Leave the option off in CI.

For the whole lane, use a Python with Pillow and pyelftools and keep the
same `PYTHONPATH` at configure time and at run time. Put the RV32 binutils
on `PATH` for `firmware_size`. Install Node.js for `webui_plugin_navigation`
and provide the mbedTLS sources for `settings_store_oracle`. When CMake
disables a test for a missing tool, CTest names it under “The following
tests did not run”.

The default and full lanes check the license in the SDK's nested Lucide submodule.
With `freeink-sdk` initialized, replace `/absolute/path/to/lucide` with a local
Lucide checkout containing the pinned commit and run this offline from the repository root.

```sh
GIT_ALLOW_PROTOCOL=file git -C freeink-sdk -c submodule.libs/assets/Icons/lucide.url=/absolute/path/to/lucide submodule update --init --no-fetch -- libs/assets/Icons/lucide
```

With [ccache](https://ccache.dev) on PATH, [compiler_cache.cmake](cmake/compiler_cache.cmake) compiles the C and C++ sources through it at the next configure of an empty build directory. All checkouts share the cache of ccache itself (`ccache -p` shows the directory). Set `CRUST_CCACHE=0` while configuring for a build without it, or `CRUST_CCACHE=/path/to/ccache` for a binary that is not on PATH. The [standalone compiler driver](host_cxx.py) applies the same rule at test time for the oracles that call it. It caches each source separately and always links and runs the executable. Cargo manages its own Rust artifacts.

A unit uses ccache's default direct mode to build and run its [selected tests](../.agents/rules/testing-debugging.md#host-tests-of-a-unit). It builds only what they need. This mode can reuse an old object when a new header shadows an older header of the same name. A join runs the whole lane after merging every unit, including host tools and documents. After a later merge rerun the join checks on the new last commit. Only emulator and heap checks may be skipped, with the [proof for firmware-identical builds](../.agents/rules/testing-debugging.md#firmware-identical-builds). The batch tier repeats the lane only on a different commit. A worker without a coordinator runs the whole lane once on the last commit. Run the whole lane with `CCACHE_NODIRECT=1` in the environment of both the build and CTest so ccache runs the preprocessor for every compile. CI installs no ccache and compiles everything.

Some tests abort on purpose. The entry point starts CTest through [no_crash_report.py](no_crash_report.py), so these processes do not start the system crash reporter (macOS and Linux). Exit codes and signals do not change. To get a crash report, run the test binary directly or use `ctest` without the entry point.

## Selecting tests for a unit

After configuring the tree, run the [selector](select_tests.py) from the
repository root. Replace `BASE` with the unit's parent.

```sh
python3 test/select_tests.py BASE HEAD --build build/test --why
python3 test/select_tests.py BASE HEAD --build build/test --targets
python3 test/select_tests.py BASE HEAD --build build/test --ctest
```

The selector follows file readers and adds tests from [the history map](select_map.tsv).
A program that names only a folder counts as a reader of Markdown files
in it only if the program also contains `.md`. A reference in a program
line starting with `# ` or `//` does not select a changed Markdown file.
It can miss a tree walk, a path assembled at run time or a dependency through
a linked archive. Use `--also NAME ...` for card tests and `--failed FILE`
for previous failures, one name per line. Use the same options for all
three commands. Build the listed targets before printing the CTest command.
The target list covers paths in commands and test environments. If a test
opens an unnamed output, add the missing target and rerun it.

After a miss at the join, add a line to the map. Separate the source path
prefix, test and reason with tabs. Give the unit or commit that showed
the link. Use a trailing slash for a directory. For each changed path,
all rows with the longest matching prefix apply. Keep the tests from the
reader search too. A test can be a single default-lane CTest name or
`folder:test/dir` for all default-lane tests that read a file in that
folder or its subfolders, including through imports and includes.
`--why` shows the reader and map lines that selected each test.

The default lane runs `select_tests` on small fixtures and `select_map`
on the configured tree. To check every row without selecting a change, run
`python3 test/select_tests.py HEAD HEAD --build build/test`. Fix the named
line if a prefix no longer matches a tracked path or a target resolves to
no default-lane test. On non-Mac hosts, the configured check counts and
skips missing names registered by a literal `add_test(NAME ...)` in the
true branch of `if(APPLE)`, unless a label excludes them from the default
lane. On a Mac, every target must still resolve in the configured tree.
Without `--build` the selector uses CMake text and
warns about unresolved targets because it can miss generated names.
