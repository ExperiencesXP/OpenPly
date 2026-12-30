#!/usr/bin/env bash
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/release-assets.sh"
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"

reject() {
  if bash "$script" "$1" > /dev/null 2>&1 || [[ -e SHA256SUMS.txt ]]; then
    echo "Expected rejection for $1 with files: " * >&2
    exit 1
  fi
}

for file in OpenPly_x64-setup.exe OpenPly_x64_en-US.msi OpenPly_amd64.deb OpenPly_amd64.AppImage \
  openply-mcp_0.1.0_windows-x64.zip openply-mcp_0.1.0_linux-x64.tar.gz openply-mcp_0.1.0_mac.tar.gz; do
  reject skipped
  echo sample > "$file"
done
bash "$script" skipped
[[ "$(wc -l < SHA256SUMS.txt)" -eq 7 ]]
rm SHA256SUMS.txt
reject failure
reject success
echo extra > other.msi
reject skipped
rm other.msi
echo extra > .hidden
reject skipped
rm .hidden
echo sample > OpenPly_aarch64.dmg
reject success
touch OpenPly_x64.dmg
reject success
echo sample > OpenPly_x64.dmg
reject skipped
bash "$script" success
[[ "$(wc -l < SHA256SUMS.txt)" -eq 9 ]]

# Reproduce the merged Windows and Linux artifacts from the v0.1.0 run.
mkdir merged
cd merged
mkdir nsis msi deb appimage
exe=OpenPly_0.1.0_x64-setup.exe
echo setup > "nsis/$exe"
echo msi > msi/OpenPly_0.1.0_x64_en-US.msi
echo deb > deb/OpenPly_0.1.0_amd64.deb
echo appimage > appimage/OpenPly_0.1.0_amd64.AppImage
for file in windows-x64.zip linux-x64.tar.gz mac.tar.gz; do echo mcp > "openply-mcp_0.1.0_$file"; done
echo original > "$exe"
reject skipped
[[ "$(cat "$exe")" == original ]]
rm "$exe"
echo extra > nsis/.hidden
reject skipped
rm nsis/.hidden
bash "$script" skipped
[[ "$(wc -l < SHA256SUMS.txt)" -eq 7 ]]
[[ -f "$exe" && -f OpenPly_0.1.0_x64_en-US.msi ]]
[[ -f OpenPly_0.1.0_amd64.deb && -f OpenPly_0.1.0_amd64.AppImage ]]
sha256sum --check --strict SHA256SUMS.txt

# Signing SHA256SUMS.txt for the in-app updater.
sign="$(dirname "$script")/sign-release.sh"
cd "$tmp/merged"
printf '# no keys yet\n' > "$tmp/no-keys"
env -u MINISIGN_SECRET_KEY bash "$sign" v0.1.0 "$tmp/no-keys" > /dev/null
[[ ! -e SHA256SUMS.txt.minisig ]]
printf 'RWShJybZiE5NRii94SfvOENPTnoEKkwuaIxuJG74VcVydE2aiAN8w4xA\n' > "$tmp/one-key"
if env -u MINISIGN_SECRET_KEY bash "$sign" v0.1.0 "$tmp/one-key" > /dev/null 2>&1; then
  echo "Expected an unsigned release to be refused once a key is listed" >&2
  exit 1
fi
[[ ! -e SHA256SUMS.txt.minisig ]]
if MINISIGN_SECRET_KEY=x bash "$sign" 'v1;rm' "$tmp/no-keys" > /dev/null 2>&1; then
  echo "Expected an invalid tag to be refused" >&2
  exit 1
fi

if command -v minisign > /dev/null; then
  minisign -G -W -f -p "$tmp/a.pub" -s "$tmp/a.key" > /dev/null
  minisign -G -W -f -p "$tmp/b.pub" -s "$tmp/b.key" > /dev/null
  { echo '# release key'; sed -n 2p "$tmp/b.pub"; sed -n 2p "$tmp/a.pub"; } > "$tmp/keys"
  MINISIGN_SECRET_KEY="$(cat "$tmp/a.key")" bash "$sign" v0.1.0 "$tmp/keys" > /dev/null
  [[ "$(minisign -V -Q -p "$tmp/a.pub" -m SHA256SUMS.txt -x SHA256SUMS.txt.minisig)" == "openply-release v0.1.0" ]]
  sed -n 2p "$tmp/b.pub" > "$tmp/other-key"
  if MINISIGN_SECRET_KEY="$(cat "$tmp/a.key")" bash "$sign" v0.1.0 "$tmp/other-key" > /dev/null 2>&1; then
    echo "Expected a secret key matching no listed key to be refused" >&2
    exit 1
  fi
  [[ ! -e SHA256SUMS.txt.minisig ]]
elif [[ -n "${CI:-}" ]]; then
  echo "minisign is required in CI; install it before running this script." >&2
  exit 1
else
  echo "minisign is not installed; skipped the signing round trip." >&2
fi

# Release notes must find a pre-release section such as v0.3.0-2 and reject unbracketed headings.
notes="$(dirname "$script")/release-notes.sh"
printf '# Changelog\n\n## [0.3.0-2] - 2026-12-27\n\n### Fixed\n- A test note.\n\n## [0.2.0] - 2026-12-22\n\n- An older note.\n' > "$tmp/changelog.md"
out="$(bash "$notes" v0.3.0-2 "$tmp/changelog.md")"
[[ "$out" == *"A test note."* ]]
[[ "$out" != *"An older note."* ]]
if bash "$notes" v0.3.0 "$tmp/changelog.md" > /dev/null 2>&1; then
  echo "Expected release notes for a missing version to fail" >&2
  exit 1
fi
printf '# Changelog\n\n## 0.3.0-2 - 2026-12-27\n\n- Unbracketed heading.\n' > "$tmp/unbracketed.md"
if bash "$notes" v0.3.0-2 "$tmp/unbracketed.md" > /dev/null 2>&1; then
  echo "Expected an unbracketed changelog heading to be refused" >&2
  exit 1
fi

# Preflight accepts a pre-release section and refuses an unbracketed heading.
pre="$tmp/preflight"
mkdir -p "$pre/tools/release" "$pre/apps/openply/src-tauri/icons" "$pre/apps/openply/ui" "$pre/docs"
cp "$(dirname "$script")/preflight.sh" "$(dirname "$script")/release-notes.sh" "$pre/tools/release/"
printf '#!/usr/bin/env bash\nexit 0\n' > "$pre/tools/release/test-release-assets.sh"
printf '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.3.0-2"\nlicense = "AGPL-3.0-or-later"\nrepository = "https://example.invalid/openply-test"\n' > "$pre/Cargo.toml"
printf '{"version":"0.3.0-2","bundle":{"icon":["icons/32x32.png","icons/128x128.png","icons/128x128@2x.png","icons/icon.icns","icons/icon.ico","icons/icon.png"],"resources":{"../../../LICENSE":"LICENSE","../../../THIRD_PARTY_NOTICES.md":"THIRD_PARTY_NOTICES.md"}}}\n' > "$pre/apps/openply/src-tauri/tauri.conf.json"
printf '{"version":"0.3.0-2"}\n' > "$pre/apps/openply/ui/package.json"
for icon in 32x32.png 128x128.png 128x128@2x.png icon.icns icon.ico icon.png; do echo x > "$pre/apps/openply/src-tauri/icons/$icon"; done
echo license > "$pre/LICENSE"
echo notices > "$pre/THIRD_PARTY_NOTICES.md"
printf '{"heldout_games":1,"positions":[{"case":"obf-heldout-test","expected":"brilliant","predicted":"brilliant"}]}\n' > "$pre/docs/grading-parity.json"
printf 'On 1 Chess.com Game Review labels from 1 held-out games, OpenPly matches 100.0%% of labels (1 of 1) and finds 1 of 1 Brilliants\n' > "$pre/README.md"
printf '# Changelog\n\n## [0.3.0-2] - 2026-12-27\n\n- A note.\n' > "$pre/CHANGELOG.md"
bash "$pre/tools/release/preflight.sh" --allow-dirty > /dev/null
printf '# Changelog\n\n## 0.3.0-2 - 2026-12-27\n\n- A note.\n' > "$pre/CHANGELOG.md"
if out="$(bash "$pre/tools/release/preflight.sh" --allow-dirty 2>&1)"; then
  echo "Expected preflight to refuse an unbracketed changelog heading" >&2
  exit 1
fi
[[ "$out" == *"no release section"* ]]

# A candidate's Debian package must sort below the final release and above the one before it.
if command -v dpkg-deb > /dev/null; then
  deb_version="$(dirname "$script")/deb-version.sh"
  package() {
    mkdir -p "$tmp/deb/DEBIAN" "$tmp/deb/usr/bin"
    printf 'Package: open-ply\nVersion: %s\nArchitecture: amd64\nMaintainer: Test\nDescription: Test\n' "$1" \
      > "$tmp/deb/DEBIAN/control"
    echo app > "$tmp/deb/usr/bin/openply-app"
    chmod 755 "$tmp/deb/usr/bin/openply-app"
    dpkg-deb --root-owner-group --build "$tmp/deb" "$tmp/$1.deb" > /dev/null
  }
  package 0.3.0-1
  # What this guards against: dpkg takes the candidate for the newer one.
  dpkg --compare-versions "$(dpkg-deb --field "$tmp/0.3.0-1.deb" Version)" gt 0.3.0
  contents="$(dpkg-deb --contents "$tmp/0.3.0-1.deb")"
  bash "$deb_version" "$tmp/0.3.0-1.deb" > /dev/null
  candidate="$(dpkg-deb --field "$tmp/0.3.0-1.deb" Version)"
  [[ "$candidate" == '0.3.0~1' ]]
  [[ "$(dpkg-deb --contents "$tmp/0.3.0-1.deb")" == "$contents" ]]
  dpkg --compare-versions "$candidate" lt 0.3.0
  dpkg --compare-versions "$candidate" gt 0.2.0
  dpkg --compare-versions "$candidate" lt '0.3.0~2'
  package 0.3.0
  before="$(sha256sum "$tmp/0.3.0.deb")"
  bash "$deb_version" "$tmp/0.3.0.deb" > /dev/null
  [[ "$(sha256sum "$tmp/0.3.0.deb")" == "$before" ]]
else
  echo "dpkg-deb is not installed; skipped the Debian version check." >&2
fi
