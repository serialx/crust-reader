#!/bin/sh
# Usage after configuring: test/run_host_tests.sh [default|full|historical|exhaustive|mutation] [build-dir]
set -eu
export CARGO_BUILD_JOBS=1
lane=${1:-default}
build=${2:-build/test}
case "$lane" in
  default) set -- -LE 'mutation|historical|exhaustive' ;;
  full) set -- ;;
  mutation|historical|exhaustive) set -- -L "^$lane$" ;;
  *) echo "Unknown test lane: $lane" >&2; exit 2 ;;
esac
if [ "$lane" = default ]; then
  cmake --build "$build" --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}"
else
  cmake --build "$build" --target all xp_on_demand_binaries --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}"
fi
# Some tests abort child processes on purpose. On Linux a 1-byte core limit makes
# the kernel skip a piped crash handler such as Ubuntu's apport, which is slow.
if command -v prlimit >/dev/null 2>&1; then
  prlimit --pid $$ --core=1: || true
fi
exec ctest --test-dir "$build" --output-on-failure -j "${CTEST_PARALLEL_LEVEL:-4}" "$@"
