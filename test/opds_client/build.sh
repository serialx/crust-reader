#!/bin/sh
set -eu
out=$1
cd "$(dirname "$0")"
net=../../freeink-sdk/libs/network
(
cd ../../rust
cargo build --locked -j 2 -p xp-core -p xp-ui --target-dir "$out/target"
lib="$out/target/debug"
rustc --edition=2021 -O --crate-type staticlib --extern "xp_core=$lib/libxp_core.rlib" \
  --extern "xp_ui=$lib/libxp_ui.rlib" -L "dependency=$lib/deps" ../test/opds_client/main.rs -o "$out/libcandidate.a"
)
case "$(uname -s)" in Darwin) strip=-Wl,-dead_strip ;; *) strip=-Wl,--gc-sections ;; esac
for mode in wolf plain; do
  flags=""
  if [ "$mode" = wolf ]; then flags=-DFREEINK_NET_WOLFSSL=1; fi
  c++ "$strip" -std=c++20 -O2 $flags '-DCROSSPOINT_VERSION="fixture"' \
    -I../opds_auth -I"$net" -I"$net/Opds/include" -I"$net/JsonSax/include" -I"$net/SecureNet/include" \
    -I"$net/SecureNet/test/host/stubs" -I"$net/Opds/test/host/stubs" \
    -Inative -I../../src -I../../lib/HttpHeader -I../../rust/crates/xp-ffi/include -I../tls_wire/host -I../chapter_html_slim_parser/stubs \
    -include "$net/Opds/test/host/stubs/Arduino.h" \
    Oracle.cpp ../../src/network/OpdsHttpPhysical.cpp "$net"/Opds/src/*.cpp "$net/JsonSax/src/StreamingJsonParser.cpp" \
    ../../src/network/HttpDownloader.cpp native/network/OpdsHttpTransport.cpp ../../src/util/UrlUtils.cpp \
    ../../lib/HttpHeader/HttpText.cpp "$out/libcandidate.a" -lexpat -o "$out/$mode"
done
