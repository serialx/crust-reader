#!/bin/sh
# The guest uses this same source root in -ffile-prefix-map.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
if [ -n "${CRUST_PREVIEW_SYSROOT:-}" ]; then
    set -- "$@" "--remap-path-prefix=$CRUST_PREVIEW_SYSROOT=/crust-rust"
fi
exec "$@" "--remap-path-prefix=$root=/crust"
