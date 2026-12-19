#!/usr/bin/env bash
# Pre-release verification script for OpenPly public desktop installers.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$repo_root"

fail() {
  echo "preflight FAILED: $*" >&2
  exit 1
}

echo "==> Checking version parity"
cargo_ver="$(python3 -c 'import tomllib, pathlib; print(tomllib.loads(pathlib.Path("Cargo.toml").read_text())["workspace"]["package"]["version"])')"
tauri_ver="$(python3 -c 'import json, pathlib; print(json.loads(pathlib.Path("apps/openply/src-tauri/tauri.conf.json").read_text())["version"])')"
ui_ver="$(python3 -c 'import json, pathlib; print(json.loads(pathlib.Path("apps/openply/ui/package.json").read_text())["version"])')"
[[ -f CHANGELOG.md ]] || fail "CHANGELOG.md is missing"
changelog_ver="$(python3 - <<'EOF'
import pathlib, re, sys
text = pathlib.Path("CHANGELOG.md").read_text()
m = re.search(r"^##\s+\[?([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)\]?", text, re.M)
if not m:
    sys.exit(1)
print(m.group(1))
EOF
)" || fail "could not find a release version heading in CHANGELOG.md"

echo "  Cargo.toml:      $cargo_ver"
echo "  tauri.conf.json: $tauri_ver"
echo "  ui/package.json: $ui_ver"
echo "  CHANGELOG.md:    $changelog_ver"

if [[ "$cargo_ver" != "$tauri_ver" || "$cargo_ver" != "$ui_ver" || "$cargo_ver" != "$changelog_ver" ]]; then
  fail "version mismatch across Cargo.toml ($cargo_ver), tauri.conf.json ($tauri_ver), ui/package.json ($ui_ver), and CHANGELOG.md ($changelog_ver)"
fi

echo "==> Checking required bundle icons and legal files"
for file in LICENSE THIRD_PARTY_NOTICES.md; do
  [[ -f "$file" && -s "$file" ]] || fail "missing or empty $file"
done

for icon in \
  apps/openply/src-tauri/icons/32x32.png \
  apps/openply/src-tauri/icons/128x128.png \
  apps/openply/src-tauri/icons/128x128@2x.png \
  apps/openply/src-tauri/icons/icon.icns \
  apps/openply/src-tauri/icons/icon.ico \
  apps/openply/src-tauri/icons/icon.png; do
  [[ -f "$icon" && -s "$icon" ]] || fail "missing or empty required icon: $icon"
done

python3 - <<'EOF'
import json, pathlib, sys
cfg = json.loads(pathlib.Path("apps/openply/src-tauri/tauri.conf.json").read_text())
base = pathlib.Path("apps/openply/src-tauri")
icons = cfg.get("bundle", {}).get("icon", [])
required = {
    "icons/32x32.png",
    "icons/128x128.png",
    "icons/128x128@2x.png",
    "icons/icon.icns",
    "icons/icon.ico",
    "icons/icon.png",
}
missing_cfg = sorted(required - set(icons))
if missing_cfg:
    print(f"tauri.conf.json bundle.icon missing required entries: {missing_cfg}", file=sys.stderr)
    sys.exit(1)
for icon in icons:
    p = base / icon
    if not p.is_file() or p.stat().st_size == 0:
        print(f"tauri.conf.json icon missing or empty: {p}", file=sys.stderr)
        sys.exit(1)
resources = cfg.get("bundle", {}).get("resources", {})
for target in ("LICENSE", "THIRD_PARTY_NOTICES.md"):
    if target not in resources.values():
        print(f"tauri.conf.json bundle.resources missing {target}", file=sys.stderr)
        sys.exit(1)
EOF

echo "==> Checking git status is clean"
if [[ -n "$(git status --porcelain)" ]]; then
  git status --short >&2
  fail "working tree is not clean"
fi

echo "==> Running tools/release/test-release-assets.sh"
bash tools/release/test-release-assets.sh

echo "preflight OK (version $cargo_ver)"
