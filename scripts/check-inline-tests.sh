#!/bin/sh
# Fails when an inline `#[cfg(test)] mod tests` cannot name what keeps it inline.
#
# CLAUDE.md places a test by one question: does it need to reach something that
# is not `pub`? If yes it goes inline, and it names the private item it reaches;
# if no it goes in crates/<crate>/tests/, which cargo compiles as a separate
# crate linking the library the way a real consumer does.
#
# That rule was prose, and the prose went stale -- it described 24 files as "a
# handful" while the tree had grown past it (#131 phase 4). The names live in
# inline-test-baseline instead, one line per file, and this checks that each one
# is still true. Two shapes of justification, because there are two ways a
# `tests/` consumer can be shut out:
#
#   <path> <item>     the tests reach <item>, which <path> declares private,
#                     pub(crate) or pub(super)
#   <path> mod:<seg>  <path> sits under `mod <seg>;`, declared without `pub`,
#                     so nothing in it is reachable from outside the crate at
#                     any visibility -- `kargo-cli` is wholly this, being a
#                     binary
#
# A justification that stops holding fails: widen an item to `pub` and the file
# owes either a different private item or a move out to tests/.
#
#   check-inline-tests.sh           # gate
#   check-inline-tests.sh --list    # every inline test mod and its reason
set -u

BASELINE="$(dirname "$0")/inline-test-baseline"
LIST=0

case "${1:-}" in
    --list) LIST=1 ;;
    '') ;;
    *) echo "usage: check-inline-tests.sh [--list]" >&2; exit 2 ;;
esac

if [ ! -f "$BASELINE" ]; then
    echo "check-inline-tests: no baseline at $BASELINE" >&2
    exit 1
fi

# Every file under crates/*/src carrying an inline test mod, path-normalised:
# find prints backslashes under Git for Windows and the baseline is committed
# with forward ones.
measure() {
    find crates -path '*/src/*' -name '*.rs' -exec grep -l '^[[:space:]]*mod tests' {} + 2>/dev/null |
        tr '\\' '/' | sort
}

# Every awk read of the baseline strips a trailing CR first. .gitattributes
# pins the file to LF, but a reason field that picked one up would otherwise
# feed `\r` into the greps below and fail every line for the wrong reason.

# The visibility a baseline reason claims, re-derived from the tree.
holds() {
    file="$1"
    reason="$2"

    case "$reason" in
        mod:*)
            seg="${reason#mod:}"
            crate="$(printf '%s' "$file" | cut -d/ -f2)"
            # Nowhere declared `pub mod`, and still declared at all. The
            # widening check comes first: a `pub mod` also stops matching the
            # plain form, and "it is pub now" is the useful half to report.
            if grep -rqE "^[[:space:]]*pub mod ${seg};" "crates/$crate/src" 2>/dev/null; then
                echo "\`${seg}\` is now \`pub mod\`, so the file is reachable from tests/"
                return 1
            fi
            if ! grep -rqE "^[[:space:]]*mod ${seg};" "crates/$crate/src" 2>/dev/null; then
                echo "no module \`mod ${seg};\` declared in crates/$crate/src"
                return 1
            fi
            ;;
        *)
            item="$reason"
            decl='(async )?(fn|struct|enum|const|static|type|trait)'
            if grep -qE "^pub ${decl} ${item}\b" "$file"; then
                echo "\`${item}\` is now \`pub\`; name another private item or move the tests out"
                return 1
            fi
            if ! grep -qE "^(pub\(crate\) |pub\(super\) )?${decl} ${item}\b" "$file"; then
                echo "declares no \`${item}\`; the baseline names something that is gone"
                return 1
            fi
            ;;
    esac
    return 0
}

if [ "$LIST" -eq 1 ]; then
    measure | while read -r file; do
        reason="$(awk -v f="$file" '{ sub(/\r$/, "") } $1 == f { print $2 }' "$BASELINE")"
        printf '%-58s %s\n' "$file" "${reason:-<not baselined>}"
    done
    exit 0
fi

failures=0
fail() {
    if [ "$failures" -eq 0 ]; then
        echo "error: inline test placement check failed" >&2
    fi
    failures=$((failures + 1))
    printf '%-58s %s\n' "$1" "$2" >&2
}

measured="$(measure)"

# Every inline test mod is accounted for, and its reason still holds.
for file in $measured; do
    reason="$(awk -v f="$file" '{ sub(/\r$/, "") } $1 == f { print $2 }' "$BASELINE")"
    if [ -z "$reason" ]; then
        fail "$file" "has an inline test mod but no line in $(basename "$BASELINE")"
        continue
    fi
    if ! why="$(holds "$file" "$reason")"; then
        fail "$file" "$why"
    fi
done

# A baseline line whose file no longer has inline tests fails too, so the list
# stays an exact record rather than drifting into a wishlist: moving tests out
# means deleting the line.
for listed in $(awk '{ sub(/\r$/, "") } !/^[ \t]*(#|$)/ { print $1 }' "$BASELINE"); do
    printf '%s\n' "$measured" | grep -qxF "$listed" ||
        fail "$listed" "baselined but has no inline test mod; delete its line"
done

if [ "$failures" -ne 0 ]; then
    cat >&2 <<'EOF'

Each inline `#[cfg(test)] mod tests` must name what keeps it inline, in
scripts/inline-test-baseline. A test that reaches only `pub` items belongs in
crates/<crate>/tests/ instead. See ## Testing in CLAUDE.md.
EOF
    exit 1
fi

printf 'inline tests: %d files, each naming the non-pub item it reaches\n' \
    "$(printf '%s\n' "$measured" | grep -c .)" >&2
