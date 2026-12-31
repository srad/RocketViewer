#!/usr/bin/env bash
set -euo pipefail

echo "=== RocketViewer V8 (v1.0.0) Full Verification Suite ==="

echo "==> [1/7] Checking formatting..."
cargo fmt --all -- --check

echo "==> [2/7] Running Clippy across workspace..."
cargo clippy --workspace --all-targets -- -D warnings

echo "==> [3/7] Running Clippy on Rune native UI feature (pinned #df5f7f73)..."
cargo clippy -p rv-ui-rune --features rune-ui --all-targets -- -D warnings

echo "==> [4/7] Running full workspace test suite..."
cargo test --workspace --all-targets

echo "==> [5/7] Running Rune native UI headless test suite..."
cargo test -p rv-ui-rune --features rune-ui

echo "==> [6/7] Running RocketViewer 12-stage end-to-end self-test..."
cargo run -p rv-ui-rune -- --self-test

echo "==> [7/7] Checking optional llvm-cov coverage..."
if command -v cargo-llvm-cov >/dev/null 2>&1; then
    cargo llvm-cov --workspace --summary-only
else
    echo "cargo-llvm-cov not installed; skip coverage summary (install with: cargo install cargo-llvm-cov)"
fi

echo ""
echo "All RocketViewer V8 (v1.0.0) checks passed!"
