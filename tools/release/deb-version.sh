#!/usr/bin/env bash
# Give the Debian package of a release candidate a version that sorts below the final release.
#
#   tools/release/deb-version.sh <package.deb>...
#
# Tauri writes the app's version into the package as it is. In `0.3.0-1` dpkg reads the `-1` as a
# Debian revision, which makes the candidate newer than `0.3.0`, so apt would refuse the final
# release as a downgrade. `~` sorts before everything: `0.3.0~1` < `0.3.0`. Only the package's own
# Version field changes, not the file name, the app or the tag. Final versions are left alone.
set -euo pipefail

(( $# > 0 )) || { sed -n '2,4p' "$0" >&2; exit 2; }

for deb in "$@"; do
  version="$(dpkg-deb --field "$deb" Version)"
  if [[ "$version" != *-* ]]; then
    echo "$deb: $version is a final version"
    continue
  fi
  final="${version%%-*}"
  candidate="${version#*-}"
  new="$final~${candidate//-/.}"
  dpkg --compare-versions "$new" lt "$final"

  work="$(mktemp -d)"
  trap 'rm -rf -- "$work"' EXIT
  dpkg-deb --raw-extract "$deb" "$work/root"
  sed -i "s/^Version: .*/Version: $new/" "$work/root/DEBIAN/control"
  # gzip, as Tauri writes it: older dpkg versions cannot read Ubuntu's default, zstd.
  dpkg-deb --root-owner-group -Zgzip --build "$work/root" "$work/new.deb" > /dev/null
  [[ "$(dpkg-deb --field "$work/new.deb" Version)" == "$new" ]]
  cat -- "$work/new.deb" > "$deb"
  rm -rf -- "$work"
  echo "$deb: $version -> $new"
done
