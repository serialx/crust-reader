#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
export RUSTC_BOOTSTRAP=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
build_dir=build/notes
mkdir -p "$build_dir"
json_dir="${ARDUINOJSON_DIR:-build/test/_deps/arduinojson-src/src}"
sdk=freeink-sdk/libs/network/SecureNet
# Keep the SDK and the fault-injecting client in separate translation units.
python3 test/host_cxx.py c++ -std=c++20 -Itest/notes/socket -Itest/tls_wire/host -I"$sdk/include" -DSecureHttpClient=WireHttpClient \
  -c test/notes/Loopback.cpp -o "$build_dir/wire.o"
python3 test/host_cxx.py c++ -std=c++20 -Itest/tls_wire/host -I"$sdk/include" -c "$sdk/src/SecureClient.cpp" -o "$build_dir/client.o"
for client in clipping-test app-test; do
  if [ "$client" = clipping-test ]; then
    source=src/clippings/ClippingSync.cpp
    flag=-DXP_CLIPPING_TEST
    archive=${XP_CLIPPING_ARCHIVE:-}
  else
    source=test/notes/legacy/ClippingSync.cpp
    flag=
    archive=${XP_TEST_RUST_ARCHIVE:-}
  fi
  if [ -z "$archive" ]; then
    cargo build --manifest-path rust/Cargo.toml --target-dir build/rust-host \
      -p xp-ffi --features "$client,sd-font-catalog" --release --locked
    archive=build/rust-host/release/libxp_ffi.a
  fi
  for chip in ESP32C3 ESP32S3; do
    x3=0
    if [ "$chip" = ESP32C3 ]; then x3=1; fi
    python3 test/host_cxx.py c++ "-DFREEINK_DEVICE_X3=$x3" -Itest/build_scratch/stubs -std=c++20 -Wall -Wextra -Werror -Wno-unused-parameter -fno-exceptions \
      $flag -DXP_NOTES_WIRE -DXP_APP_TEST -DXP_SD_FONT_CATALOG "-DCONFIG_IDF_TARGET_$chip=1" -I"$json_dir" \
      -Itest/clipping_sync/stubs -Itest/clipping_store/stubs -Itest/library_builder/stubs \
      -Itest -Itest/sdfont_legacy/abi -Itest/reader_lifecycle -Irust/crates/xp-ffi/include \
      -Isrc -Isrc/clippings -Ilib/Memory -Ilib/Serialization -Ilib/Utf8 \
      test/clipping_sync/ClippingSyncTest.cpp "$source" \
      test/notes/legacy/ClippingStore.cpp lib/Utf8/Utf8.cpp lib/Memory/BuildScratch.cpp \
      test/cmake/xp_ffi_host.cpp "$build_dir/wire.o" "$build_dir/client.o" "$archive" \
      -o "$build_dir/$chip-$client"
  done
done
for chip in ESP32C3 ESP32S3; do
  python3 test/notes/wire.py "$build_dir/$chip-app-test" "$build_dir/$chip-clipping-test"
done
