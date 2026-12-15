#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

version="$1"
if [[ ! "$version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)-crust\.([0-9]+)$ ]]; then
  echo '::error::Use a version of the form M.m.p-crust.n.'
  exit 1
fi

# The updater needs a trailing NUL in its 32-byte tag and 48-byte asset buffers.
longest_asset="crust-${version}-metalio_eink4.bin"
if (( ${#version} >= 32 || ${#longest_asset} >= 48 )); then
  echo '::error::The version is too long for the updater (maximum 23 characters).'
  exit 1
fi

# The updater parses each component as a signed 32-bit integer.
for component in "${BASH_REMATCH[@]:1}"; do
  component="${component#"${component%%[!0]*}"}"
  if [[ ${#component} -gt 10 || (${#component} -eq 10 && "$component" > 2147483647) ]]; then
    echo '::error::Version components must fit in a signed 32-bit integer.'
    exit 1
  fi
done

configured_version="$(awk '
  /^\[/ { in_version_section = ($0 == "[crosspoint]") }
  in_version_section && /^version = / { sub(/^version = /, ""); print; exit }
' platformio.ini)"
if [[ "$version" != "$configured_version" ]]; then
  echo '::error::The version must match [crosspoint] version in platformio.ini.'
  exit 1
fi
