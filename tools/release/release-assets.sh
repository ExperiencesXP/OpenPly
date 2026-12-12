#!/usr/bin/env bash
# Run in a flat directory of release assets, before creating SHA256SUMS.txt.
set -euo pipefail
shopt -s nullglob dotglob

require_one() {
  local pattern="$1"
  shift
  if (( $# != 1 )); then
    echo "Expected one $pattern installer, found $#" >&2
    exit 1
  fi
  if [[ ! -f "$1" || ! -s "$1" || -L "$1" || ! "$1" =~ ^[A-Za-z0-9][A-Za-z0-9._+-]*$ ]]; then
    echo "Invalid or empty release asset: $1" >&2
    exit 1
  fi
}

require_one 'Windows NSIS' *-setup.exe
require_one 'Windows MSI' *.msi
require_one 'Linux Debian' *.deb
require_one 'Linux AppImage' *.AppImage
expected=4
if [[ "${1:?pass the macOS job result}" == success ]]; then
  require_one 'Apple Silicon' *_aarch64.dmg
  require_one 'Intel Mac' *_x64.dmg
  expected=6
elif [[ "$1" != skipped ]]; then
  echo "Unexpected macOS build result: $1" >&2
  exit 1
fi

assets=(*)
if (( ${#assets[@]} != expected )); then
  echo "Unexpected files in release directory: ${assets[*]}" >&2
  exit 1
fi
sha256sum -- "${assets[@]}" > SHA256SUMS.txt
sha256sum --check --strict SHA256SUMS.txt
