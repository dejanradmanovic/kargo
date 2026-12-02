#!/bin/sh
# PostToolUse hook: tells Claude to cut the prose when it has just written a
# Rust file whose comment lines outweigh what the code justifies.
#
# Wired from .claude/settings.json on Write|Edit. Reads the hook payload on
# stdin, pulls out the path, and defers the measuring to
# check-comment-budget.sh so the gate and the hook cannot disagree.
set -u

payload="$(cat)"

path="$(printf '%s' "$payload" | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -1)"
[ -n "$path" ] || exit 0

# Unescape the JSON backslashes a Windows path arrives with.
path="$(printf '%s' "$path" | sed 's|\\\\|/|g')"

case "$path" in
    *.rs) ;;
    *) exit 0 ;;
esac
[ -f "$path" ] || exit 0

dir="$(dirname "$0")"
report="$(sh "$dir/check-comment-budget.sh" "$path" 2>&1)" && exit 0

cat >&2 <<EOF
$report

$path is mostly commentary. Re-read it and delete every comment that does not
say something the code cannot say. One line is usually enough; a paragraph
almost never is.
EOF
exit 2
