# Native plugin catalog reference

`PluginCatalogActivity.cpp` and `.h` are the native plugin catalog that the
Rust owner (`rust/crates/xp-ffi/src/app/catalog/plugins/binding/screen.rs`)
replaced. `PluginHubInstallActivity.cpp` and `.h` are the native Plugin Hub
install that the Rust owner (`rust/crates/xp-ffi/src/app/catalog/hub.rs`)
replaced. They are not built into the firmware.

The shared bases in `activities/` are frozen copies of
`src/activities/CatalogActivity.{cpp,h}` and `src/activities/CatalogUiActivity.{cpp,h}`
from `1cafa53655ed096495fbb90eafd02cb1ce3fb250`. The directory preserves the
include paths in both plugin headers. The Rust catalog shell owns these
screens in firmware. Keep the copies intact when changing the device code.

Host tests compile parts of them as the native reference:
- `test/ui_runtime/custom_gates.py` and `stale_publication.py`: input rejection
  and scene publication.
- `test/test_plugin_browse_list_index.py`: request and error-routing checks.
- `test/ui_catalog/test_review.py` and `test_adapter.py`: network callbacks,
  popup publication, unauthorized Back and the auth poll.
- `../credentials/`: credentials and token files compared with the Rust
  owner on the shipping request path.

`../ShippingRequest.h` is the shipping request path (the physical request leaf
plus `xp_plugin_exchange`) for harnesses that called the retired
`pluginhttp::request` and `requestToFile`.
