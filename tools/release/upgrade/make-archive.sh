#!/usr/bin/env bash
# Write an archive with the code of tag v0.2.0, to test the upgrade from it.
#
#   tools/release/upgrade/make-archive.sh <new openply.sqlite> [games] [extra puzzles]
#
# 0 games gives the archive of a first start. The committed fixture has 12 games. The checkout of
# the tag is kept in OPENPLY_UPGRADE_WORK (default: target/upgrade) and reused.
set -euo pipefail

if [[ $# -lt 1 || $# -gt 3 ]]; then
  sed -n '2,8p' "$0" >&2
  exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
work="${OPENPLY_UPGRADE_WORK:-$root/target/upgrade}"
source="$work/v0.2.0"
output="$(realpath -m "$1")"

if [[ ! -f "$source/Cargo.toml" ]]; then
  git -C "$root" rev-parse --verify --quiet 'refs/tags/v0.2.0^{commit}' >/dev/null ||
    { echo "Fetch the tag first: git fetch origin tag v0.2.0 --no-tags" >&2; exit 1; }
  mkdir -p "$source"
  git -C "$root" archive v0.2.0 | tar -x -C "$source"
fi
# The desktop crate embeds the built UI. The generator never shows it.
mkdir -p "$source/apps/openply/ui/dist" "$source/apps/openply/src-tauri/examples"
touch "$source/apps/openply/ui/dist/index.html"
cp "$here/make-archive-0.2.0.rs" "$source/apps/openply/src-tauri/examples/make-archive.rs"

cd "$source"
cargo run --release --locked -p openply-app --example make-archive -- "$output" "${2:-12}" "${3:-0}"
