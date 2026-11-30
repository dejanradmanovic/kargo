#!/bin/sh
# Fails when a crate depends on a kargo crate the architecture forbids.
#
# The dependency direction in CLAUDE.md is a hard constraint and nothing
# checked it, which is how `kargo-cli` came to depend on `kargo-compiler`
# despite the rule saying it depends on three crates only.
#
# ALLOWED lists, per crate, the kargo crates it may depend on. It is a
# whitelist rather than a list of forbidden edges, so a new edge has to be
# added here deliberately -- and adding one is the moment to ask whether the
# architecture changed or the change is wrong.
#
#   check-crate-dependencies.sh           # gate
#   check-crate-dependencies.sh --list    # the edges as they are today
set -u

case "${1:-}" in
    --list) LIST=1 ;;
    '') LIST=0 ;;
    *) echo "usage: check-crate-dependencies.sh [--list]" >&2; exit 2 ;;
esac

ALLOWED=$(cat <<'EOF'
kargo-util
kargo-core      kargo-util
kargo-maven     kargo-core kargo-util
kargo-resolver  kargo-core kargo-maven kargo-util
kargo-toolchain kargo-util
kargo-compiler  kargo-core kargo-maven kargo-toolchain kargo-util
kargo-plugin    kargo-core kargo-util
kargo-lint      kargo-core kargo-util
kargo-ops       kargo-core kargo-compiler kargo-lint kargo-maven kargo-plugin kargo-resolver kargo-toolchain kargo-util
kargo-cli       kargo-core kargo-ops kargo-util
EOF
)

# Dependencies only. A dev-dependency is a test-time edge and does not shape
# the architecture: kargo-core's tests may reach for whatever they need.
edges() {
    for manifest in crates/*/Cargo.toml; do
        crate=$(basename "$(dirname "$manifest")")
        awk -v crate="$crate" '
            /^\[/ { in_deps = ($0 == "[dependencies]") }
            in_deps && /^kargo-[a-z]+/ {
                name = $0
                sub(/[.[:space:]=].*$/, "", name)
                print crate, name
            }
        ' "$manifest"
    done
}

if [ "$LIST" -eq 1 ]; then
    edges
    exit 0
fi

status=0
edges | while read -r crate dep; do
    allowed=$(printf '%s\n' "$ALLOWED" | awk -v c="$crate" '$1 == c { $1 = ""; print }')
    if [ -z "$allowed" ]; then
        echo "error: $crate is not in the architecture list in $0" >&2
        exit 1
    fi
    case " $allowed " in
        *" $dep "*) ;;
        *)
            echo "error: $crate must not depend on $dep" >&2
            echo "       see the dependency direction in CLAUDE.md" >&2
            exit 1
            ;;
    esac
done || status=1

[ "$status" -eq 0 ] || exit 1

# A crate listed but absent would mean the list has gone stale.
printf '%s\n' "$ALLOWED" | while read -r crate _; do
    [ -n "$crate" ] || continue
    if [ ! -f "crates/$crate/Cargo.toml" ]; then
        echo "error: $crate is in the architecture list but has no manifest" >&2
        exit 1
    fi
done || exit 1

echo "crate dependencies: $(edges | wc -l | tr -d ' ') edges, all permitted" >&2
