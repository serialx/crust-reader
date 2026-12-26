#!/bin/sh
set -eu
cd "$(dirname "$0")/../../rust"
export CARGO_BUILD_JOBS=4 RUSTC_BOOTSTRAP=1
root=../test/dlg_legacy
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cc -std=c17 -O3 -c "$root/qrcode.c" -o "$out/qr.o"
cc -std=c17 -O3 -c "$root/reference.c" -o "$out/ref.o"
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo build --locked -p xp-core
rustc --edition 2021 -O "$root/compare.rs" --extern xp_core=target/debug/libxp_core.rlib -L dependency=target/debug/deps -C link-arg="$out/qr.o" -C link-arg="$out/ref.o" -o "$out/compare"
"$out/compare"
