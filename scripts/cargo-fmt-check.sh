#!/usr/bin/env bash
set -euo pipefail

# Check-only formatting gate. `cargo fmt --all -- --check` exits 0 when
# rustfmt ignored an option in rustfmt.toml (an unknown option, or an unstable
# option on a stable toolchain) and only prints a warning. The configured
# style was then not the style that was checked, so that case fails here.

fail() {
    echo "cargo-fmt-check: FAIL: $*" >&2
}

if ! command -v cargo >/dev/null 2>&1; then
    fail "cargo not found on PATH."
    exit 1
fi

status=0
output="$(cargo fmt --all -- --check 2>&1)" || status=$?
if [ -n "$output" ]; then
    printf '%s\n' "$output"
fi

if [ "$status" -ne 0 ]; then
    fail "cargo fmt --all -- --check exited with status $status."
    echo "cargo-fmt-check: run 'cargo fmt --all' and review the diff." >&2
    exit 1
fi

if grep -q "^Warning: " <<<"$output"; then
    fail "rustfmt printed a configuration warning, so part of the rustfmt configuration was not applied."
    echo "cargo-fmt-check: remove the reported option from rustfmt.toml." >&2
    exit 1
fi

echo "cargo-fmt-check: formatting matches."
