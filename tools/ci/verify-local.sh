#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

if (( $# > 1 )) || [[ $# == 1 && $1 != --a11y ]]; then
  echo "Usage: bash tools/ci/verify-local.sh [--a11y]" >&2
  exit 2
fi

cargo fmt --all -- --check
bash tools/release/test-release-assets.sh
npm --prefix apps/openply/ui ci
npm --prefix apps/openply/ui test -- --maxWorkers=4
npm --prefix apps/openply/ui run build
if [[ -z ${CHROMIUM_PATH:-} || ${1:-} == --a11y ]]; then
  npx --prefix apps/openply/ui playwright install --only-shell chromium
fi
npm --prefix apps/openply/ui run smoke
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# Windows virtual environments commonly provide python.exe only.
if python3 -c 'import chess, numpy, sklearn' 2>/dev/null; then
  bash tools/ci/test-python.sh python3
elif python -c 'import chess, numpy, sklearn' 2>/dev/null; then
  bash tools/ci/test-python.sh python
else
  echo >&2
  echo "!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!" >&2
  echo "WARNING: SKIPPED the Python test suites because chess, numpy and sklearn" >&2
  echo "are not installed. Install them and run the checks again:" >&2
  echo "  python3 -m pip install -r tools/ci/requirements.txt" >&2
  echo "  bash tools/ci/verify-local.sh" >&2
  echo "!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!" >&2
  echo >&2
fi

if [[ ${1:-} == --a11y ]]; then
  npm --prefix apps/openply/ui run a11y
fi
