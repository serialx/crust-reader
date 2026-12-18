#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../rust"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo build --locked -p xp-core
rustc --edition=2021 -O --crate-name opds_alloc -A dead_code \
  -L dependency=target/debug/deps --extern xp_core=target/debug/libxp_core.rlib \
  ../test/opds2_compat/Alloc.rs -o "$work/probe"
python3 ../test/opds2_compat/oracle.py --cases | "$work/probe"
