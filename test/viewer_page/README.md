# Picture viewer page

`ViewerPageDiff` gives the same BMP files and row streams to the Rust page
(`rust/crates/xp-ffi/src/app/viewer/{page,pack}.rs`) and to the C++ page of
6d07ff598 in `reference/`. It compares the stored page, the painted passes in
both polarities, the errors, the file reads and the allocations.

```sh
cmake --build build/test --target ViewerPageDiff
ctest --test-dir build/test --output-on-failure -j 8 -R ViewerPageDiff
python3 test/viewer_page/faults.py build/test -j 4
```

The last command changes the C++ in one place at a time and requires a
difference each time. The button hints are not part of this test; the
`Retained*` tests in `test/text_golden/retained` draw them.
