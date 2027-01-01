#!/bin/sh
# The guest uses this same source root in -ffile-prefix-map.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
exec "$@" "--remap-path-prefix=$root=/crust"
