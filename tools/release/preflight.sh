#!/usr/bin/env bash
# Pre-release verification script for OpenPly public desktop releases.
#
# Checks:
#   1. Version parity across Cargo.toml, tauri.conf.json, ui/package.json, and CHANGELOG.md.
#   2. Workspace crate Cargo.toml metadata (license.workspace = true, repository.workspace = true).
#   3. Presence of required desktop bundle icons and legal notices (LICENSE, THIRD_PARTY_NOTICES.md).
#   4. README.md move-class benchmark numbers match docs/grading-parity.json.
#   5. Passing release-asset manifest tests (tools/release/test-release-assets.sh).
#   6. Clean git working tree (pass --allow-dirty to skip only the git-clean check locally).
set -euo pipefail

ALLOW_DIRTY=0
for arg in "$@"; do
  case "$arg" in
    --allow-dirty) ALLOW_DIRTY=1 ;;
    -h|--help)
      sed -n '2,10p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown argument: $arg" >&2
      exit 2
      ;;
  esac
done

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "OK: $*"
}

# 1 & 2 & 3: Version parity, workspace crate metadata, bundle icons, and legal notices.
python3 - <<'PY'
import json
import pathlib
import re
import subprocess
import sys
import tomllib

root = pathlib.Path(".")

cargo_toml = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
ws_pkg = cargo_toml["workspace"]["package"]
cargo_ver = ws_pkg["version"]
ws_license = ws_pkg.get("license")
ws_repo = ws_pkg.get("repository")

if ws_license != "AGPL-3.0-or-later":
    sys.exit(f"FAIL: workspace.package.license must be AGPL-3.0-or-later (got {ws_license!r})")
if not ws_repo:
    sys.exit("FAIL: workspace.package.repository must be set in Cargo.toml")

tauri_path = root / "apps/openply/src-tauri/tauri.conf.json"
tauri_conf = json.loads(tauri_path.read_text(encoding="utf-8"))
tauri_ver = tauri_conf["version"]

ui_pkg_path = root / "apps/openply/ui/package.json"
ui_pkg = json.loads(ui_pkg_path.read_text(encoding="utf-8"))
ui_ver = ui_pkg["version"]

if not (cargo_ver == tauri_ver == ui_ver):
    sys.exit(
        f"FAIL: version mismatch: Cargo.toml={cargo_ver}, "
        f"tauri.conf.json={tauri_ver}, ui/package.json={ui_ver}"
    )

changelog_path = root / "CHANGELOG.md"
if not changelog_path.is_file():
    sys.exit("FAIL: CHANGELOG.md is missing")
notes = subprocess.run(
    ["bash", "tools/release/release-notes.sh", f"v{cargo_ver}", str(changelog_path)],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
    check=False,
)
if notes.returncode != 0:
    sys.exit(f"FAIL: CHANGELOG.md has no release section for version {cargo_ver}")
print(f"OK: version parity verified ({cargo_ver}) across Cargo.toml, tauri.conf.json, ui/package.json, CHANGELOG.md")

# Check every workspace member inherits license.workspace and repository.workspace.
members = cargo_toml["workspace"]["members"]
for member in members:
    member_toml = root / member / "Cargo.toml"
    data = tomllib.loads(member_toml.read_text(encoding="utf-8"))
    pkg = data.get("package", {})
    if pkg.get("license") != {"workspace": True}:
        sys.exit(f"FAIL: {member_toml} must set license.workspace = true")
    if pkg.get("repository") != {"workspace": True}:
        sys.exit(f"FAIL: {member_toml} must set repository.workspace = true")
print(f"OK: all {len(members)} workspace crates inherit license.workspace and repository.workspace ({ws_license})")

# Check required desktop bundle icons.
tauri_dir = tauri_path.parent
configured_icons = tauri_conf.get("bundle", {}).get("icon", [])
required_icons = {
    "icons/32x32.png",
    "icons/128x128.png",
    "icons/128x128@2x.png",
    "icons/icon.icns",
    "icons/icon.ico",
    "icons/icon.png",
}
missing_cfg = sorted(required_icons - set(configured_icons))
if missing_cfg:
    sys.exit(f"FAIL: tauri.conf.json bundle.icon is missing required icons: {', '.join(missing_cfg)}")
for rel in configured_icons:
    icon_file = tauri_dir / rel
    if not icon_file.is_file() or icon_file.stat().st_size == 0:
        sys.exit(f"FAIL: bundle icon missing or empty: {icon_file}")
print(f"OK: all {len(configured_icons)} bundle icons present and non-empty")

# Check LICENSE, THIRD_PARTY_NOTICES.md, and bundled resources.
for legal in ("LICENSE", "THIRD_PARTY_NOTICES.md"):
    p = root / legal
    if not p.is_file() or p.stat().st_size == 0:
        sys.exit(f"FAIL: required legal file missing or empty: {legal}")

resources = tauri_conf.get("bundle", {}).get("resources", {})
if not isinstance(resources, dict):
    sys.exit("FAIL: tauri.conf.json bundle.resources must be a mapping")
targets = set(resources.values())
for required_target in ("LICENSE", "THIRD_PARTY_NOTICES.md"):
    if required_target not in targets:
        sys.exit(f"FAIL: tauri.conf.json bundle.resources must ship {required_target}")
for src in resources:
    resolved = (tauri_dir / src).resolve()
    if not resolved.is_file() or resolved.stat().st_size == 0:
        sys.exit(f"FAIL: bundled resource source missing or empty: {src}")
print("OK: LICENSE and THIRD_PARTY_NOTICES.md present and wired into bundle.resources")

# 4: README.md move-class benchmark numbers match docs/grading-parity.json.
parity_path = root / "docs/grading-parity.json"
if not parity_path.is_file():
    sys.exit("FAIL: docs/grading-parity.json is missing")
parity = json.loads(parity_path.read_text(encoding="utf-8"))
heldout = [p for p in parity.get("positions", []) if str(p.get("case", "")).startswith("obf-heldout-")]
if not heldout:
    sys.exit("FAIL: docs/grading-parity.json has no obf-heldout-* positions")
total_labels = len(heldout)
matched_labels = sum(1 for p in heldout if p.get("predicted") == p.get("expected"))
match_pct = f"{matched_labels / total_labels * 100:.1f}"
bril_total = sum(1 for p in heldout if p.get("expected") == "brilliant")
bril_hit = sum(1 for p in heldout if p.get("expected") == "brilliant" and p.get("predicted") == "brilliant")
heldout_games = parity.get("heldout_games")

readme_text = (root / "README.md").read_text(encoding="utf-8")
bench_re = re.compile(
    r"On\s+([\d,]+)\s+Chess\.com Game Review labels from\s+([\d,]+)\s+held-out games,\s+"
    r"OpenPly matches\s+(\d+\.\d+)%\s+of labels(?:\s+\(([\d,]+)\s+of\s+([\d,]+)\))?\s+"
    r"and finds\s+([\d,]+)\s+of\s+([\d,]+)\s+Brilliants"
)
m = bench_re.search(readme_text)
if not m:
    sys.exit("FAIL: README.md is missing the expected move-class benchmark summary sentence")
r_total = int(m.group(1).replace(",", ""))
r_games = int(m.group(2).replace(",", ""))
r_pct = m.group(3)
r_matched = int(m.group(4).replace(",", "")) if m.group(4) else None
r_total2 = int(m.group(5).replace(",", "")) if m.group(5) else None
r_bril_hit = int(m.group(6).replace(",", ""))
r_bril_total = int(m.group(7).replace(",", ""))

mismatches = []
if r_total != total_labels:
    mismatches.append(f"total labels: README={r_total} vs json={total_labels}")
if r_games != heldout_games:
    mismatches.append(f"held-out games: README={r_games} vs json={heldout_games}")
if r_pct != match_pct:
    mismatches.append(f"match %: README={r_pct}% vs json={match_pct}%")
if r_matched is not None and r_matched != matched_labels:
    mismatches.append(f"matched labels: README={r_matched} vs json={matched_labels}")
if r_total2 is not None and r_total2 != total_labels:
    mismatches.append(f"total labels (paren): README={r_total2} vs json={total_labels}")
if r_bril_hit != bril_hit or r_bril_total != bril_total:
    mismatches.append(f"Brilliants: README={r_bril_hit}/{r_bril_total} vs json={bril_hit}/{bril_total}")
if mismatches:
    sys.exit("FAIL: README.md benchmark numbers disagree with docs/grading-parity.json: " + "; ".join(mismatches))
print(
    f"OK: README.md benchmark numbers match docs/grading-parity.json "
    f"({matched_labels}/{total_labels} = {match_pct}%, {bril_hit}/{bril_total} Brilliants across {heldout_games} games)"
)
PY

# 5: Release asset & checksum manifest script tests.
bash tools/release/test-release-assets.sh
pass "tools/release/test-release-assets.sh passed"

# 6: Clean git working tree check.
if [[ "$ALLOW_DIRTY" -eq 0 ]]; then
  status="$(git status --porcelain)"
  if [[ -n "$status" ]]; then
    echo "FAIL: git working tree is not clean:" >&2
    echo "$status" >&2
    exit 1
  fi
  pass "git working tree is clean"
else
  echo "SKIP: git clean check skipped (--allow-dirty)"
fi

echo "Release preflight checks passed."
