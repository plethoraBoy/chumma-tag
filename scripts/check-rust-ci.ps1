# Run the same checks as the GitHub Actions Rust CI workflow.
# Usage: scripts/check-rust-ci.ps1
# Exits non-zero on the first failing check.
# Native commands report failure through $LASTEXITCODE, not exceptions, so the
# script forces 'Continue' (Cargo writes progress to stderr, which PowerShell
# would otherwise treat as a terminating error when the parent sets 'Stop').
$ErrorActionPreference = 'Continue'
Set-Location (Join-Path $PSScriptRoot '..')

$checks = @(
    @{ Name = 'cargo fmt --all -- --check'; Args = @('fmt', '--all', '--', '--check') },
    @{ Name = 'cargo check --workspace --all-targets --all-features'; Args = @('check', '--workspace', '--all-targets', '--all-features') },
    @{ Name = 'cargo clippy --workspace --all-targets --all-features -- -D warnings'; Args = @('clippy', '--workspace', '--all-targets', '--all-features', '--', '-D', 'warnings') },
    @{ Name = 'cargo test --workspace --all-features'; Args = @('test', '--workspace', '--all-features') },
    @{ Name = 'rune mobile cargo check'; Args = @('check', '--manifest-path', 'apps/mobile/rune/Cargo.toml', '--all-targets', '--locked') },
    @{ Name = 'rune mobile cargo test'; Args = @('test', '--manifest-path', 'apps/mobile/rune/Cargo.toml') }
)

foreach ($check in $checks) {
    Write-Host -NoNewline ("{0} ... " -f $check.Name)
    & cargo @($check.Args)
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'FAIL'
        Write-Host ("`n[{0}] failed with exit code {1}" -f $check.Name, $LASTEXITCODE)
        exit $LASTEXITCODE
    }
    Write-Host 'PASS'
}

Write-Host "`nAll Rust CI checks passed."
