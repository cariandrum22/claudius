#!/usr/bin/env bash
# Shared entry point for the Git hooks and GitHub Actions.
set -euo pipefail

fail() {
    printf 'commitlint: %s\n' "$*" >&2
    exit 1
}

lint() {
    [[ $1 =~ [^[:space:]] ]] || fail 'empty message'
    printf '%s\n' "$1" | commitlint --config commitlint.config.cjs
}

resolve() {
    git rev-parse --verify --quiet --end-of-options "$1^{commit}" || fail "invalid revision: $1"
}

history() {
    [[ $(git rev-parse --is-shallow-repository) == false ]] || fail 'full history required'
    local revisions sha message
    revisions=$(git rev-list --reverse --no-merges "$@")
    if [[ -z $revisions ]]; then
        [[ $mode != pr ]] || fail 'empty pull request range'
        echo 'No new non-merge commits.'
        return
    fi
    while read -r sha; do
        message=$(git log -1 --format=%B "$sha")
        lint "$message"
    done <<<"$revisions"
}

# A new branch or an unreachable old tip has no local comparison base.
# GitHub caps push payloads at 2048 commits. Never accept a partial list.
event_history() {
    local ids
    ids=$(jq -er --arg before "$1" --arg after "$2" '
        select(.before == $before and .after == $after)
        | select(.commits | type == "array")
        | select((.commits | length) == (.size // (.commits | length)))
        | .commits | map(.id)
        | select(length < 2048 and all(.[]; test("^[0-9a-f]{40}$")))
        | join("\n")
    ' "$3") || fail "missing, mismatched or possibly truncated push history"
    history --no-walk=unsorted --stdin <<<"$ids"
}

mode=${1:?expected message, title, pr, push or pre-push}
zero=0000000000000000000000000000000000000000
case $mode in
message)
    message=$(git stripspace --strip-comments <"${2:?missing commit message file}")
    lint "$message"
    ;;
title)
    [[ ${PR_NUMBER:-} =~ ^[1-9][0-9]*$ ]] || fail 'missing PR number'
    : "${PR_TITLE:?missing PR title}"
    [[ $PR_TITLE != *$'\n'* && $PR_TITLE != *$'\r'* ]] || fail 'multiline PR title'
    lint "$PR_TITLE"
    lint "$PR_TITLE (#$PR_NUMBER)"
    ;;
pr | push)
    from=${2:?missing base SHA}
    to=$(resolve "${3:?missing head SHA}")
    if [[ $mode == push && -n ${4:-} ]] && ! git cat-file -e "$from^{commit}" 2>/dev/null; then
        event_history "$from" "$to" "$4"
    elif [[ $mode == push && $from == "$zero" ]]; then
        history "$to"
    else
        from=$(resolve "$from")
        history "$from..$to"
    fi
    ;;
pre-push)
    # Hook runners expose refs through the environment, not Git's stdin.
    from=${PRE_COMMIT_FROM_REF:-}
    to=${PRE_COMMIT_TO_REF:-}
    remote=${PRE_COMMIT_REMOTE_NAME:-}
    if [[ $to == "$zero" && -n $remote ]]; then
        exit 0 # Ref deletion
    elif [[ -z $from && -z $to && -n $remote ]]; then
        to=$(resolve "${PRE_COMMIT_LOCAL_BRANCH:?missing local ref}")
    elif [[ -z $from || -z $to ]]; then
        fail 'missing or incomplete pre-push range'
    else
        to=$(resolve "$to")
    fi
    if [[ -z $from || $from == "$zero" ]]; then
        [[ -n $remote ]] || fail 'missing remote for new ref'
        # A fetch from a fork says nothing about the destination's history.
        history "$to" --not --remotes="$remote"
    else
        from=$(resolve "$from")
        history "$from..$to"
    fi
    ;;
*) fail "unknown mode: $mode" ;;
esac
