#!/usr/bin/env bash
# Run the checkout with secret-resolution metrics or a CPU profile.
set -euo pipefail

project_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
profile=dev
cpu=false

while (($#)); do
    case $1 in
    --release)
        profile=release
        ;;
    --pprof | --flamegraph)
        if [[ $1 == --flamegraph ]]; then
            echo "Deprecated --flamegraph option. Use --pprof for a protobuf CPU profile." >&2
        fi
        cpu=true
        ;;
    -h | --help)
        cat <<'HELP'
Usage: scripts/profile.sh [--release] [--pprof] -- <claudius arguments>

    --release     Run an optimized build.
    --pprof       Use the optimized profiling build with debug symbols.
    --flamegraph  Deprecated alias for --pprof.
    -h, --help    Show this help.

Use only synthetic inputs. Debug and trace logs can include secret values.
Keep sensitive logs and 1Password references out of shared reports.
The build uses Cargo and jq, both available in nix develop.
With --pprof, secrets run profiles Claudius while it waits for the child.
Open profile-run-command-<unix-seconds>.pb in the working directory with pprof.

Examples:
    just profile -- secrets run -- echo hello
    just profile-release -- secrets run -- echo hello
    just profile --pprof -- secrets run -- echo hello
HELP
        exit 0
        ;;
    --)
        shift
        break
        ;;
    *)
        break
        ;;
    esac
    shift
done

if [[ $cpu == true ]]; then
    build=(--profile profiling --features profiling)
else
    build=(--profile "$profile")
fi

# Build in the checkout for rustup, then run from the caller's directory.
# Ask Cargo for the executable so custom target directories also work.
binary=$(
    cd "$project_root"
    cargo build --locked --bin claudius "${build[@]}" --message-format=json-render-diagnostics |
        jq -er 'select(.reason == "compiler-artifact" and .target.name == "claudius" and .executable != null) | .executable'
)

export CLAUDIUS_PROFILE=1
export RUST_LOG="${RUST_LOG:-info}"
time "$binary" "$@"
