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
