#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
# git-hooks.nix installs the hooks and links its generated configuration.
exec nix develop --command test -L .pre-commit-config.yaml
