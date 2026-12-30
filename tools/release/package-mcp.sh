#!/usr/bin/env bash
# Pack a built openply-mcp with its guide and licence: package-mcp.sh <program> <windows-x64|linux-x64|mac> <output directory>
set -euo pipefail
program="$1"
platform="$2"
mkdir -p "$3"
out="$(cd "$3" && pwd)"
root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$("$program" --version | tr -d '\r')"
version="${version#openply-mcp }"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]
name="openply-mcp_${version}_$platform"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/$name"
cp "$program" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$work/$name/"
cp "$root/crates/openply-mcp/README.md" "$work/$name/README.md"
cd "$work"
if [[ "$platform" == windows-* ]]; then
  7z a -tzip -bso0 "$name.zip" "$name"
  mv "$name.zip" "$out/"
else
  chmod 755 "$name/openply-mcp"
  tar -czf "$out/$name.tar.gz" "$name"
fi
