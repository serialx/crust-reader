#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
export RUSTC_BOOTSTRAP=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
cargo build --manifest-path rust/Cargo.toml --target-dir build/rust-host -p xp-ffi --features notes-test,sd-font-catalog --release --locked
mkdir -p build/notes
python3 test/host_cxx.py c++ -std=c++20 -DXP_FFI_HOST_FAULT_INJECTION -DXP_APP_TEST -DXP_SD_FONT_CATALOG -Itest/sdfont_legacy/abi -Itest/reader_lifecycle -Itest/notes/stubs -Itest/clipping_sync/stubs -Isrc/vocabulary -Isrc -Ilib/Utf8 -Ilib/Epub -Irust/crates/xp-ffi/include \
 test/notes/Compare.cpp src/vocabulary/VocabularyStore.cpp test/dictionary_engine/legacy/HtmlToPlainText.cpp lib/Epub/Epub/htmlEntities.cpp lib/Utf8/Utf8.cpp test/cmake/xp_ffi_host.cpp build/rust-host/release/libxp_ffi.a -o build/notes/compare
python3 test/dictionary_engine/public.py build/notes/compare
python3 test/notes/selection.py
