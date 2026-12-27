#!/usr/bin/env bash
# Print the CHANGELOG.md section of a release tag. Fails when there is none.
# Usage: release-notes.sh <tag> <changelog>
set -euo pipefail
tr -d '\r' < "$2" | awk -v version="${1#v}" '
  /^## / { found = index($0, "## [" version "]") == 1; next }
  found && (started || NF) { started = 1; print }
  END { exit !started }
'
