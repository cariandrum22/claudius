#!/usr/bin/env bash
set -euo pipefail

version=$(taplo get -f rust-toolchain.toml toolchain.channel)
if [[ $(taplo get -f Cargo.toml package.rust-version) != "$version" ||
    $(taplo get -f clippy.toml msrv) != "$version" ]]; then
    echo "Align the package and Clippy MSRV with rust-toolchain.toml" >&2
    exit 1
fi

taplo get -f Cargo.toml -o json workspace.lints |
    jq -e '(.rust.unsafe_code == "forbid") and (.clippy | length > 0)' >/dev/null
manifests=$(cargo metadata --format-version 1 --locked --no-deps |
    jq -er '.workspace_members as $ids | .packages[] | select(.id | IN($ids[])) | .manifest_path')
while IFS= read -r manifest; do
    if ! taplo get -f "$manifest" -o json lints.workspace | jq -e '. == true' >/dev/null; then
        echo "$manifest must inherit the workspace lints" >&2
        exit 1
    fi
done <<<"$manifests"
