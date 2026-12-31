#!/usr/bin/env bash
# Run the same check-only hooks as CI.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ ! -L .pre-commit-config.yaml ]]; then
    echo "Enter nix develop to generate .pre-commit-config.yaml." >&2
    exit 1
fi
pre-commit run --all-files --show-diff-on-failure
scripts/test-commitlint.sh
