#!/usr/bin/env bash
# Run in the directory containing the downloaded release artifacts.
set -euo pipefail
shopt -s nullglob dotglob

# Multi-path uploads preserve subdirectories below bundle/ even when
# download-artifact merges the archives. Publish and checksum bare filenames.
for dir in nsis msi deb appimage; do
  [[ -d "$dir" && ! -L "$dir" ]] || continue
  files=("$dir"/*)
  if (( ${#files[@]} != 1 )) || [[ ! -f "${files[0]}" || -L "${files[0]}" ]]; then
    echo "Expected one regular installer in $dir/" >&2
    exit 1
  fi
  name="${files[0]##*/}"
  if [[ -e "$name" || -L "$name" ]]; then
    echo "Duplicate release asset: $name" >&2
    exit 1
  fi
  mv -- "${files[0]}" .
  rmdir -- "$dir"
done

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
require_one 'MCP for Windows' openply-mcp_*_windows-x64.zip
require_one 'MCP for Linux' openply-mcp_*_linux-x64.tar.gz
require_one 'MCP for Mac' openply-mcp_*_mac.tar.gz
expected=7
if [[ "${1:?pass the macOS job result}" == success ]]; then
  require_one 'Apple Silicon' *_aarch64.dmg
  require_one 'Intel Mac' *_x64.dmg
  expected=9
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
