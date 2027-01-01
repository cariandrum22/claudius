#!/usr/bin/env bash
# Run after just build, or set CLAUDIUS_BIN to the binary to exercise.
set -euo pipefail

project_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
claudius_bin=${CLAUDIUS_BIN:-"$project_root/target/release/claudius"}

# Pass only the example values to Claudius. Single quotes defer expansion
# until Claudius has resolved the references and started the child shell.
# shellcheck disable=SC2016
env -i PATH="$PATH" HOME="$HOME" \
    CLAUDIUS_SECRET_ACCOUNT_ID=12345 \
    CLAUDIUS_SECRET_BASE_URL='https://api.example.com/$CLAUDIUS_SECRET_ACCOUNT_ID/v1' \
    "$claudius_bin" secrets run -- sh -c 'echo "BASE_URL=$BASE_URL"'

# Resolve a second reference through SERVER_URL.
# shellcheck disable=SC2016
env -i PATH="$PATH" HOME="$HOME" \
    CLAUDIUS_SECRET_HOST=api.example.com \
    CLAUDIUS_SECRET_PORT=8443 \
    CLAUDIUS_SECRET_PROTOCOL=https \
    CLAUDIUS_SECRET_SERVER_URL='$CLAUDIUS_SECRET_PROTOCOL://$CLAUDIUS_SECRET_HOST:$CLAUDIUS_SECRET_PORT' \
    CLAUDIUS_SECRET_API_ENDPOINT='$CLAUDIUS_SECRET_SERVER_URL/v2/production' \
    "$claudius_bin" secrets run -- sh -c 'echo "API_ENDPOINT=$API_ENDPOINT"'
