# Plugin credentials: native and Rust on the shipping request path

`run.py` checks that the Rust plugin catalog owner sends credentials and
stores tokens exactly like the native `PluginCatalogActivity` it replaced.

Both sides run in one program over the same recording HTTP client and the
same memory SD card (`test/plugin_policy/stubs`):

- **Rust:** the shipping `Binding` and `Device` adapter
  (`rust/crates/xp-ffi/src/app/catalog/plugins/binding`), built with the
  shipping features plus the host-only `plugin-credential-oracle` feature.
  Every SD and HTTP call goes through `XP_PLUGIN_PHYSICAL`
  (`src/activities/plugins/PluginPhysical.cpp`) and `src/util/PluginHttpIo.cpp`,
  compiled unchanged.
- **Native:** the methods of the kept reference
  `test/plugin_catalog/native/PluginCatalogActivity.cpp`, copied unchanged by
  `native.py`. Only the retired `pluginhttp::request` and `requestToFile`
  wrappers are renamed to their copies in `../ShippingRequest.h`.
  The token read is the shipping `HalStorage::readBoundedFile`, copied from
  `lib/hal/HalStorage.cpp`.

For each case, `driver.cpp` compares:

- the screen outcome of each step;
- the full trace of HTTP calls (URL, every header, Basic pair, method, body
  hash) and SD calls;
- every SD file, byte for byte, including the token file after each write.

The steps are: fetch a browse page (token read, password grant, 401 or 403
re-grant), begin and poll a device-code sign-in (token save), and download a
book (API hop, bearer header, Basic pair, file GET re-grant).

The program prints case names, step codes, counts and hashes only. It never
prints request material. A self-check proves that a one-byte change in a
token file or a request line is reported.

## Not compared

- Log lines. The tags differ (`PHTP`/`PCAT`), and the Rust owner logs
  through its shell.
- The file transfer itself. Both owners hand the file GET to the same
  boundary; the harness records the request there. On the device it is the
  shared catalog transfer (the shell's `download`), which the OPDS browser also uses.
- The work after a good download (book cache, library index, events). The
  trace stops at the last file GET.
- The manifest load trace. The comparison starts at the first credential step.

## Run

```sh
python3 test/plugin_catalog/credentials/run.py --build /tmp/credentials \
  --json-include <ArduinoJson src>
```

`--archive <libxp_ffi.a>` reuses an archive already built with
`--features chapter-test,sd-font-catalog,plugin-credential-oracle`.
The CMake test is `plugin_catalog_credentials`.
