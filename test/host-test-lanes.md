Configure with `cmake -S test -B build/test -G Ninja -DCMAKE_BUILD_TYPE=Release`.
Run `test/run_host_tests.sh` for the default host suite or `test/run_host_tests.sh full` for every lane.
The entry point accepts a lane name and an optional build directory. Use `mutation` for changes to an owner or its sensitivity harness, `historical` for reference implementations and recorders, and `exhaustive` for corpus and algorithm changes. Run the five-package Rust suite separately as in CI.

The configure Python must provide Pillow for `ui_screens`. Select it with
`-DPython3_EXECUTABLE=/path/to/python-with-Pillow` and reconfigure if it
changes. Without Pillow the test fails with a configuration hint.
For a reduced local run only, configure with `-DCRUST_TEST_ALLOW_NO_PILLOW=ON`
to register `ui_theme_repeats` when Pillow is missing. This omits the
rest of the UI tool tests. Leave the option off in CI.

The default and full lanes check the license in the SDK's nested Lucide submodule.
With `freeink-sdk` initialized, replace `/absolute/path/to/lucide` with a local
Lucide checkout containing the pinned commit and run this offline from the repository root.

```sh
GIT_ALLOW_PROTOCOL=file git -C freeink-sdk -c submodule.libs/assets/Icons/lucide.url=/absolute/path/to/lucide submodule update --init --no-fetch -- libs/assets/Icons/lucide
```

With [ccache](https://ccache.dev) on PATH, [compiler_cache.cmake](cmake/compiler_cache.cmake) compiles the C and C++ sources through it at the next configure of an empty build directory. All checkouts share the cache of ccache itself (`ccache -p` shows the directory). Set `CRUST_CCACHE=0` while configuring for a build without it, or `CRUST_CCACHE=/path/to/ccache` for a binary that is not on PATH. The [standalone compiler driver](host_cxx.py) applies the same rule at test time for the oracles that call it. It caches each source separately and always links and runs the executable. Cargo manages its own Rust artifacts.

A unit uses ccache's default direct mode to build and run its [selected tests](../.agents/rules/testing-debugging.md#host-tests-of-a-unit). It builds only what they need. This mode can reuse an old object when a new header shadows an older header of the same name. A join runs the whole lane, and the batch tier repeats it only on a different commit. A worker without a coordinator runs the whole lane once on the last commit. Run the whole lane with `CCACHE_NODIRECT=1` in the environment of both the build and CTest so ccache runs the preprocessor for every compile. CI installs no ccache and compiles everything.

Some tests abort on purpose. The entry point starts CTest through [no_crash_report.py](no_crash_report.py), so these processes do not start the system crash reporter (macOS and Linux). Exit codes and signals do not change. To get a crash report, run the test binary directly or use `ctest` without the entry point.
