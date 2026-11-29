#!/bin/sh
# Checks one commit subject against the convention in CLAUDE.md:
#
#     <type>(<scope>): <description>
#
# Used by two callers, so that local commits and pull requests are held to the
# same rule: .githooks/commit-msg checks the message being written, and
# .github/workflows/conventions.yml checks the pull request title. The title is
# the one that matters most -- pull requests are squash-merged, so the title is
# what lands on main and what the changelog is generated from.
#
#   check-conventional-subject.sh --subject "feat(core): add flavors"
#   check-conventional-subject.sh --file .git/COMMIT_EDITMSG
set -u

# Exactly the list in CLAUDE.md. `chore` is the one that covers build
# config, dependencies and CI, so there is deliberately no `ci` or `build`.
TYPES='feat|fix|refactor|docs|test|chore|perf'

usage() {
    printf 'usage: %s (--subject <text> | --file <path>)\n' "$0" >&2
    exit 2
}

[ "$#" -eq 2 ] || usage

case $1 in
    --subject) subject=$2 ;;
    # A commit message's first line, with comment lines skipped so that the
    # template git hands the hook does not become the subject.
    --file)
        [ -f "$2" ] || { printf 'error: no such file: %s\n' "$2" >&2; exit 2; }
        subject=$(grep -v '^#' "$2" | sed '/./,$!d' | head -n 1)
        ;;
    *) usage ;;
esac

root=$(git rev-parse --show-toplevel 2>/dev/null) || root=.

# Scopes are crate names minus the kargo- prefix, read from the workspace rather
# than listed here so that adding a crate does not also mean editing this file.
# `deps` and `deps-dev` are Dependabot's, set in .github/dependabot.yml.
crate_scopes=$(
    sed -n '/^members = \[/,/^]/p' "$root/Cargo.toml" |
        sed -n 's|.*"crates/kargo-\([a-z0-9-]*\)".*|\1|p'
)
scopes=$(printf '%s\ndeps\ndeps-dev\n' "$crate_scopes" | grep -v '^$' | paste -sd '|' -)

explain() {
    printf 'error: %s\n\n' "$1" >&2
    printf '  subject: %s\n\n' "$subject" >&2
    printf 'Commit subjects follow Conventional Commits (see CLAUDE.md):\n\n' >&2
    printf '    <type>(<scope>): <description>\n\n' >&2
    printf '  types:  %s\n' "$(printf '%s' "$TYPES" | tr '|' ' ')" >&2
    printf '  scopes: %s\n' "$(printf '%s' "$scopes" | tr '|' ' ')" >&2
    printf '          (optional -- omit it for a workspace-wide change)\n\n' >&2
    printf '  feat(core): add flavor and variant types to manifest parsing\n' >&2
    printf '  fix(maven): handle missing checksum in POM metadata\n' >&2
    printf '  docs: restructure the book around task-oriented guides\n' >&2
    exit 1
}

[ -n "$subject" ] && [ "$subject" != " " ] || explain 'the subject is empty'

# A revert keeps the subject it reverts, which GitHub quotes. Accept the
# wrapper and check nothing further: the inner subject already passed once.
case $subject in
    'Revert "'*'"') exit 0 ;;
esac

# Split before validating so that a wrong type and a wrong scope can be told
# apart in the message. `!` marks a breaking change.
if ! printf '%s' "$subject" | grep -Eq '^[a-z]+(\([a-z0-9-]+\))?!?: .'; then
    explain 'not of the form <type>(<scope>): <description>'
fi

type=$(printf '%s' "$subject" | sed -E 's/^([a-z]+).*/\1/')
if ! printf '%s' "$type" | grep -Eq "^($TYPES)$"; then
    explain "'$type' is not one of the allowed types"
fi

scope=$(printf '%s' "$subject" | sed -nE 's/^[a-z]+\(([a-z0-9-]+)\).*/\1/p')
if [ -n "$scope" ] && ! printf '%s' "$scope" | grep -Eq "^($scopes)$"; then
    explain "'$scope' is not one of the allowed scopes"
fi
