#!/usr/bin/env bash
# Produce HTML, LCOV, and JSON coverage reports for Shelfmark.
#
# Requirements:
#   rustup component add llvm-tools-preview
#   cargo install cargo-llvm-cov --locked
#
# Usage:
#   ./scripts/coverage.sh
#
# Environment:
#   COVERAGE_DIR        where reports are written (default: target/coverage)
#   COVERAGE_MIN_LINES  fail when line coverage is below this percentage
set -euo pipefail

cd "$(dirname "$0")/.."

if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
  cat >&2 <<'EOF'
error: cargo-llvm-cov is not installed.

Install the reporting tool and the LLVM tools it needs:
  rustup component add llvm-tools-preview
  cargo install cargo-llvm-cov --locked
EOF
  exit 1
fi

out="${COVERAGE_DIR:-target/coverage}"
min="${COVERAGE_MIN_LINES:-19}"
mkdir -p "$out"

# Run the tests once, then export every format from the same profile data so
# the numbers cannot disagree. cargo-llvm-cov writes HTML into `<out>/html`.
cargo llvm-cov --locked --all-targets --no-report --ignore-filename-regex '(^|/)tests/'
cargo llvm-cov report --html --output-dir "$out"
cargo llvm-cov report --lcov --output-path "$out/lcov.info"
cargo llvm-cov report --json --summary-only --output-path "$out/coverage-summary.json"

percent="$(python3 - "$out/coverage-summary.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    summary = json.load(handle)
print(f"{summary['data'][0]['totals']['lines']['percent']:.2f}")
PY
)"

echo "Line coverage: ${percent}% (minimum ${min}%)"
echo "HTML:  ${out}/html/index.html"
echo "LCOV:  ${out}/lcov.info"
echo "JSON:  ${out}/coverage-summary.json"

if ! awk -v percent="$percent" -v min="$min" 'BEGIN { exit !(percent + 0 >= min + 0) }'; then
  echo "error: line coverage ${percent}% is below COVERAGE_MIN_LINES=${min}%" >&2
  exit 1
fi
