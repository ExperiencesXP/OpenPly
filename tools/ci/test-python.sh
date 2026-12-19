#!/usr/bin/env bash
set -euo pipefail

for suite in tools/openply-accuracy/tests tools/data/tests tools/openply-ml/tests \
             tools/openply-parity/tools crates/openply-analysis/tools; do
  "${1:-python3}" -m unittest discover -s "$suite" -v
done
