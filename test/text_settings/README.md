# Text Settings tests

The native layout checks cover the ABI used by the preview painter.
Run the downstream tests from the rust directory with
    cargo test --locked -p xp-ffi-tests --no-default-features --tests

The geometry inputs and fingerprints are in
rust/test/xp-ffi/tests/settings_geometry.txt. Each line has the device
and theme metrics in the order read by settings_geometry.rs, then the
checksum of the 24 corresponding SDK outputs captured before removal of
the old activity. Each output contains the tab, focus, toggle, first and
drawn rows, then clipped rectangles and bold flags in paint order.
