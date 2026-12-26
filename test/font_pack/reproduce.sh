#!/bin/sh
# Supply the C3 toolchain on PATH or set RISCV_PREFIX to its absolute prefix.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cache=${1:-"$here/../../build/font-pack"}
exec python3 -B "$here/run.py" "$cache" --c3 --faults
