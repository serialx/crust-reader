#!/bin/sh
# The guest uses this same source root in -ffile-prefix-map.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
if [ -n "${CRUST_RUST_PATH_MAP:-}" ]; then
    set -- "$@" "--remap-path-prefix=$CRUST_RUST_PATH_MAP"
fi
exec "$@" "--remap-path-prefix=$root=/crust"
