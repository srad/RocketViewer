#!/usr/bin/env pwsh
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Label,
        [Parameter(Mandatory = $true)]
        [scriptblock]$Action
    )
    Write-Host "==> $Label" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "Step failed with exit code ${LASTEXITCODE}: $Label"
    }
}

Write-Host "=== RocketViewer V8 (v1.0.0) Full Verification Suite ===" -ForegroundColor Magenta

Invoke-Checked "[1/7] Checking formatting..." {
    cargo fmt --all -- --check
}

Invoke-Checked "[2/7] Running Clippy across workspace..." {
    cargo clippy --workspace --all-targets -- -D warnings
}

Invoke-Checked "[3/7] Running Clippy on Rune native UI feature (pinned #df5f7f73)..." {
    cargo clippy -p rv-ui-rune --features rune-ui --all-targets -- -D warnings
}

Invoke-Checked "[4/7] Running full workspace test suite..." {
    cargo test --workspace --all-targets
}

Invoke-Checked "[5/7] Running Rune native UI headless test suite..." {
    cargo test -p rv-ui-rune --features rune-ui
}

Invoke-Checked "[6/7] Running RocketViewer 12-stage end-to-end self-test..." {
    cargo run -p rv-ui-rune -- --self-test
}

Write-Host "==> [7/7] Checking optional llvm-cov coverage..." -ForegroundColor Cyan
if (Get-Command cargo-llvm-cov -ErrorAction SilentlyContinue) {
    cargo llvm-cov --workspace --summary-only
    if ($LASTEXITCODE -ne 0) {
        throw "Step failed with exit code ${LASTEXITCODE}: cargo llvm-cov"
    }
} else {
    Write-Host "cargo-llvm-cov not installed; skip coverage summary (install with: cargo install cargo-llvm-cov)" -ForegroundColor Yellow
}

Write-Host "`nAll RocketViewer V8 (v1.0.0) checks passed!" -ForegroundColor Green
