#!/usr/bin/env bash
# Upgrade a 0.2.0 archive on small tmpfs disks that run out of space at different points, then give
# each disk room again and check that nothing is lost. Linux only; mounting needs root.
#
#   tools/release/upgrade/full-disk.sh <0.2.0 openply.sqlite>
set -euo pipefail

[[ $# == 1 && -f $1 ]] || { sed -n '2,6p' "$0" >&2; exit 2; }
archive="$(realpath "$1")"
cd "$(dirname "$0")/../../.."

test_binary="$(cargo test --locked -p openply-app --test upgrade --no-run --message-format=json |
  python3 -c 'import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if message.get("executable") and message["target"]["name"] == "upgrade":
        print(message["executable"])')"
size=$(($(stat -c %s "$archive") / 1024))
disk="$(mktemp -d)"
trap 'mountpoint -q "$disk" && umount "$disk"; rmdir "$disk"' EXIT

# Free KiB on the disk once the archive is on it: nothing, almost nothing, half a copy, one copy.
for free in 0 32 64 256 $((size / 2)) $((size + 4096)); do
  mount -t tmpfs -o "size=$((size + 1024))k" tmpfs "$disk"
  cp "$archive" "$disk/openply.sqlite"
  used=$(df -k --output=used "$disk" | tail -1)
  mount -o "remount,size=$((used + free))k" "$disk"
  OPENPLY_TEST_UPGRADE_CHILD="$disk/openply.sqlite" "$test_binary" \
    --ignored --exact child_upgrades >/dev/null 2>&1 || true
  files="$(cd "$disk" && ls | grep -vx 'started\|outcome' | tr '\n' ' ')"
  mount -o "remount,size=$((used * 4 + 65536))k" "$disk"
  echo "== ${free} KiB free; files after the attempt: $files"
  OPENPLY_TEST_UPGRADED="$disk/openply.sqlite" OPENPLY_TEST_ORIGINAL="$archive" "$test_binary" \
    --ignored --exact --nocapture the_interrupted_archive_recovers | grep -v '^$\|^running\|^test '
  umount "$disk"
done
