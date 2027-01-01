#!/usr/bin/env bash
# Apply formatters only to repository sources. Preserve local configuration.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
format_tracked() {
    local pattern=$1
    shift
    git ls-files -z -- "$pattern" | xargs -0 -r "$@"
}
cargo fmt --all
just meta-format
format_tracked '*.nix' nixfmt
format_tracked '*.sh' shfmt -i 4 -w
format_tracked '*.toml' taplo fmt
git ls-files -z -- '*.md' '*.yaml' '*.yml' '*.json' '*.cjs' | xargs -0 -r prettier --write
