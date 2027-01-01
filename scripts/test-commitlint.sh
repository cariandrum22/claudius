#!/usr/bin/env bash
# Exercise both ways GitHub can form a squash subject, without writing to Git.
set -euo pipefail

reject() {
    if "$@" >/dev/null 2>&1; then
        printf 'Expected rejection: %s\n' "$*" >&2
        exit 1
    fi
}

gate=scripts/commitlint.sh
export PR_NUMBER=123
PR_TITLE='fix(config): preserve local settings' "$gate" title
PR_TITLE='deps(deps): bump the minor-and-patch group across 1 directory with 25 updates' "$gate" title
for subject in '' '  ' 'Merge anything' '#123 fix login' 'fix: trailing period.' 'foo: typo' 'ci(unknown): typo'; do
    PR_TITLE="$subject" reject "$gate" title
done

# At 93 characters the title just fits with the seven-character suffix.
printf -v PR_TITLE 'ci: %089d' 1
export PR_TITLE
"$gate" title
PR_TITLE="${PR_TITLE}x" reject "$gate" title

"$gate" message /dev/stdin <<<'ci: validate pull requests'
reject "$gate" message /dev/stdin <<<'not a conventional commit'
reject "$gate" message /dev/stdin <<<'# comment only'
reject "$gate" pr HEAD HEAD
PRE_COMMIT_FROM_REF=HEAD PRE_COMMIT_TO_REF='' reject "$gate" pre-push

# Model a fetched fork and a distinct destination without touching local refs
# or creating commits. Exercise revision selection independently of the wording
# of the fixture commit (which may predate these rules).
(
    gate="$PWD/$gate"
    fixture=$(mktemp -d)
    trap 'rm -rf -- "$fixture"' EXIT
    git clone -q --bare --shared . "$fixture"
    cd "$fixture"
    tip=$(git rev-list --max-count=1 --no-merges HEAD)
    base=$(git rev-parse "$tip^")
    git update-ref refs/remotes/fork/topic "$tip"
    git update-ref refs/remotes/destination/main "$base"
    export PRE_COMMIT_REMOTE_NAME=destination PRE_COMMIT_TO_REF="$tip"

    # shellcheck disable=SC2329 # The child Bash process invokes this function.
    commitlint() { cat; }
    export -f commitlint
    expected=$(git log -1 --format=%B "$tip")
    for from in "$base" 0000000000000000000000000000000000000000; do
        actual=$(PRE_COMMIT_FROM_REF="$from" "$gate" pre-push)
        if [[ $actual != "$expected" ]]; then
            echo "Expected the commit from the fork to be checked" >&2
            exit 1
        fi
    done

    # After a force push the old tip may have disappeared from the server.
    # Only the commits in the event should be checked, not their ancestors.
    missing=1111111111111111111111111111111111111111
    event="$fixture/push.json"
    jq -n --arg before "$missing" --arg after "$tip" \
        '{before: $before, after: $after, commits: [{id: $after}]}' >"$event"
    actual=$("$gate" push "$missing" "$tip" "$event")
    [[ $actual == "$expected" ]] || exit 1
    reject "$gate" push "$missing" "$base" "$event"
    reject "$gate" pr "$missing" "$tip" "$event"
    jq '.commits = (.commits[0] as $entry | [range(2048) | $entry])' "$event" >"$fixture/truncated.json"
    reject "$gate" push "$missing" "$tip" "$fixture/truncated.json"
)
