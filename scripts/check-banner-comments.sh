#!/bin/sh
# Fails on position-marker comments -- the rules of dashes and labelled
# dividers that CLAUDE.md bans.
#
# This is the one Clean Code comment rule that is mechanically checkable, and
# it is also diagnostic: a banner marks the seam where a file wanted to become
# several files, so it tends to appear exactly where a split is overdue.
#
# Bare section labels (`// Public types`, `// Helper functions`) are the same
# defect but are not gated here: no pattern separates them from a comment that
# says something, and a check that is wrong when it fires is worse than none.
#
#   check-banner-comments.sh
set -u

# Two patterns, which between them matched all 184 banners the tree carried
# when this landed, with no false positives:
#   a rule of dashes            // ------------------------------
#   a labelled divider          // -- parse_diagnostic_line ------
#
# The label is anything at all, not an identifier: the first version of this
# required `[[:alnum:]_]` after the dashes, which let `// -- `kargo test` ---`
# and `// -- --why ---` through. What makes a banner a banner is the rule of
# dashes closing it, whatever is written in the middle.
BANNERS='^[[:space:]]*//[[:space:]]*-{3,}|^[[:space:]]*//[[:space:]]*-+[[:space:]]*[^-[:space:]].*-{3,}'

found=$(grep -rnE "$BANNERS" crates --include='*.rs' || true)

if [ -n "$found" ]; then
    echo "error: banner comments are banned (see CLAUDE.md)" >&2
    printf '%s\n' "$found" >&2
    echo "" >&2
    echo "Delete the banner. If the file needs internal signposting it needs" >&2
    echo "splitting, and the banner marks where to split it." >&2
    exit 1
fi

echo "banner comments: none" >&2
