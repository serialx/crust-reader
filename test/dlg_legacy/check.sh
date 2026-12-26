#!/bin/sh
set -eu
cd "$(dirname "$0")/../../rust"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3} RUSTC_BOOTSTRAP=1
root=../test/dlg_legacy
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
cc -std=c17 -O3 -c "$root/qrcode.c" -o "$out/qr.o"
sed -n '/^bool encode(/,/^}/p; /^bool QrUtils::encodeModules(/,/^}/p' "$root/QrUtils.cpp" > "$out/caller.inc"
c++ -std=c++20 -O3 -I"$root" -I"$out" -c "$root/reference.cpp" -o "$out/ref.o"
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo build --locked -p xp-core
rustc --edition 2021 -O -C linker=c++ -C default-linker-libraries=yes "$root/compare.rs" --extern xp_core=target/debug/libxp_core.rlib -L dependency=target/debug/deps -C link-arg="$out/qr.o" -C link-arg="$out/ref.o" -o "$out/compare"
python3 - "$out/fixtures" <<'PYTHON'
import gzip
import json
import sys
with gzip.open('../test/assets_oracle/qr/goldens.json.gz') as source, open(sys.argv[1], 'wb') as out:
    for case in json.load(source)['cases']:
        if case['mode'] == 'app':
            data = bytes.fromhex(case['input'])
            out.write(bytes([case['version']]) + len(data).to_bytes(4, 'little'))
            out.write(data + bytes.fromhex(case['bitmap']))
PYTHON
"$out/compare" "$out/fixtures"
