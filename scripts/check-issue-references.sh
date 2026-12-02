#!/bin/sh
# Fails on a bare issue reference in a Rust source comment -- `(kargo#198)`,
# `kargo#190:` and the rest.
#
# The reference is the weakest part of every comment it appears in. The
# sentence in front of it already carries the reason; the number adds a second
# place to look, one that lives outside the repository, outlives the issue's
# usefulness, and cannot be checked by anything. Where the reason is genuinely
# non-local the fix is to write it, not to cite it.
#
# The history keeps what the number was for. Every such comment arrived in a
# commit whose message names the issue, so `git log -S` and `git blame` answer
# "why is this here" with the discussion rather than with a link to it. Commit
# messages, pull request titles and bodies, and CHANGELOG.md are therefore
# unaffected -- that is where an issue reference belongs.
#
# Mechanical where the wider comment sweep is not: `kargo#NNN` in a Rust
# comment is always wrong, there is no judgement in it, and a grep for it is
# the whole rule.
#
#   check-issue-references.sh
set -u

found=$(grep -rn 'kargo#[0-9]' crates --include='*.rs' || true)

if [ -n "$found" ]; then
    echo "error: bare issue references are banned in code comments (see CLAUDE.md)" >&2
    printf '%s\n' "$found" >&2
    echo "" >&2
    echo "Delete the reference. If the comment stops making sense without it," >&2
    echo "the reason was never written down -- write it, in the comment." >&2
    echo "The issue number belongs in the commit message." >&2
    exit 1
fi

echo "issue references in comments: none" >&2
