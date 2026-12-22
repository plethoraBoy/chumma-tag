#!/usr/bin/env sh
# Run the same checks as the GitHub Actions Rust CI workflow.
# Usage: scripts/check-rust-ci.sh
# Exits non-zero on the first failing check.
set -u

cd "$(dirname "$0")/.." || exit 1

fail() {
    printf 'FAIL\n'
    printf '\n[%s] failed with exit code %s\n' "$1" "$2"
    exit "$2"
}

run() {
    name=$1
    shift
    printf '%s ... ' "$name"
    "$@"
    code=$?
    if [ "$code" -ne 0 ]; then
        fail "$name" "$code"
    fi
    printf 'PASS\n'
}

run "cargo fmt --all -- --check" cargo fmt --all -- --check
run "cargo check --workspace --all-targets --all-features" cargo check --workspace --all-targets --all-features
run "cargo clippy --workspace --all-targets --all-features -- -D warnings" cargo clippy --workspace --all-targets --all-features -- -D warnings
run "cargo test --workspace --all-features" cargo test --workspace --all-features
run "rune mobile cargo check" cargo check --manifest-path apps/mobile/rune/Cargo.toml --all-targets --locked
run "rune mobile cargo test" cargo test --manifest-path apps/mobile/rune/Cargo.toml

printf '\nAll Rust CI checks passed.\n'
