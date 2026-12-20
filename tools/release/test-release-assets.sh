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

for file in OpenPly_x64-setup.exe OpenPly_x64_en-US.msi OpenPly_amd64.deb OpenPly_amd64.AppImage; do
  reject skipped
  echo sample > "$file"
done
bash "$script" skipped
[[ "$(wc -l < SHA256SUMS.txt)" -eq 4 ]]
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
[[ "$(wc -l < SHA256SUMS.txt)" -eq 6 ]]

# Reproduce the merged Windows and Linux artifacts from the v0.1.0 run.
mkdir merged
cd merged
mkdir nsis msi deb appimage
exe=OpenPly_0.1.0_x64-setup.exe
echo setup > "nsis/$exe"
echo msi > msi/OpenPly_0.1.0_x64_en-US.msi
echo deb > deb/OpenPly_0.1.0_amd64.deb
echo appimage > appimage/OpenPly_0.1.0_amd64.AppImage
echo original > "$exe"
reject skipped
[[ "$(cat "$exe")" == original ]]
rm "$exe"
echo extra > nsis/.hidden
reject skipped
rm nsis/.hidden
bash "$script" skipped
[[ "$(wc -l < SHA256SUMS.txt)" -eq 4 ]]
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
else
  echo "minisign is not installed; skipped the signing round trip." >&2
fi
