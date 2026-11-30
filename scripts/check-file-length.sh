#!/bin/sh
# Fails when a file under crates/*/src carries too many production lines.
#
# Clippy has no file-length lint and is unlikely to grow one: both attempts
# upstream were closed unmerged (rust-lang/rust-clippy#15922 and #16675), with
# the maintainers pointing at an external tool instead. So the ~400-line limit
# in CLAUDE.md is enforced here.
#
# Production lines are the lines before a file's inline `#[cfg(test)]` marker,
# or the whole file when it has none -- the same cutoff
# filter-inline-test-coverage.sh uses to strip inline tests out of the coverage
# report. The two must agree: a file counted one way here and another way there
# would have the limit and the coverage exclusion disagreeing about where its
# tests begin.
#
#   check-file-length.sh              # gate at the limit
#   check-file-length.sh --list       # every file, largest first
set -u

LIMIT=400
BASELINE="$(dirname "$0")/file-length-baseline"
LIST=0

case "${1:-}" in
    --list) LIST=1 ;;
    '') ;;
    *) echo "usage: check-file-length.sh [--list]" >&2; exit 2 ;;
esac

if [ ! -f "$BASELINE" ]; then
    echo "check-file-length: no baseline at $BASELINE" >&2
    exit 1
fi

production_lines() {
    awk '
        /#\[cfg\(test\)\]/ { print NR - 1; found = 1; exit }
        END { if (!found) print NR }
    ' "$1"
}

measure() {
    find crates -path '*/src/*' -name '*.rs' | sort | while read -r file; do
        printf '%s %s\n' "$(production_lines "$file")" "$(printf '%s' "$file" | tr '\\' '/')"
    done
}

if [ "$LIST" -eq 1 ]; then
    measure | sort -rn
    exit 0
fi

measure | awk -v limit="$LIMIT" -v baseline="$BASELINE" '
function fail(lines, path, allowed, why) {
    if (failures++ == 0) {
        printf("error: file length check failed\n") > "/dev/stderr"
        printf("%-50s %6s %6s\n", "FILE", "LINES", "ALLOW") > "/dev/stderr"
    }
    printf("%-50s %6s %6s  %s\n", path, lines, allowed, why) > "/dev/stderr"
}

BEGIN {
    while ((getline entry < baseline) > 0) {
        sub(/\r$/, "", entry)
        if (entry ~ /^[ \t]*(#|$)/) continue
        # `exit` still runs END, so the flag is what stops it reporting every
        # baselined file as missing from a measurement that never happened.
        if (split(entry, field, /[ \t]+/) != 2) {
            printf("check-file-length: malformed baseline entry: %s\n", entry) > "/dev/stderr"
            malformed = 1
            exit 1
        }
        cap[field[2]] = field[1] + 0
        order[++listed] = field[2]
    }
    close(baseline)
}

{
    measured[$2] = $1 + 0
    files++
    if ($1 + 0 <= limit) next
    if (!($2 in cap)) {
        fail($1, $2, limit, "over the limit")
    } else if ($1 + 0 > cap[$2]) {
        fail($1, $2, cap[$2], "grown past its baseline")
    }
}

# A baseline entry that no longer earns its place fails too, so the list can
# only shrink. Deleting a line is what marks a file done.
END {
    if (malformed) exit 1

    for (i = 1; i <= listed; i++) {
        path = order[i]
        if (!(path in measured)) {
            fail("-", path, cap[path], "baselined but gone; delete its line")
        } else if (measured[path] <= limit) {
            fail(measured[path], path, limit, "now fits; delete its baseline line")
        }
    }

    if (failures) {
        printf("\nSplit the file, or update its line in %s if it shrank.\n", baseline) > "/dev/stderr"
        printf("The limit is %d production lines; see CLAUDE.md.\n", limit) > "/dev/stderr"
        exit 1
    }
    printf("file length: %d files within %d production lines, %d baselined over\n",
           files, limit, listed) > "/dev/stderr"
}
'
