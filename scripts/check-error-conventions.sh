#!/bin/sh
# Fails when `KargoError::Generic` is constructed outside the module that
# defines it, and when the MSRV drifts from what the README promises.
#
# Both are rules CLAUDE.md states and nothing checked.
#
# `Generic` is the last resort: it carries no error code worth acting on and no
# help text, so reaching for it is how a failure loses the one thing that would
# have told a user what to do next. The rule is "add a variant instead", and a
# grep holds that line where prose did not. The variant's own definition and
# the test that covers its Display impl are not constructions of it.
#
# The MSRV lives in [workspace.package].rust-version, and the README states it
# for readers who have not opened Cargo.toml. A dependency bump can raise the
# floor, so the two drift apart silently unless something checks.
set -u

status=0

GENERIC=$(
    grep -rn 'KargoError::Generic' crates --include='*.rs' \
        | grep -v '^crates/kargo-util/src/errors.rs:' \
        | grep -v '^crates/kargo-util/tests/errors.rs:' \
        || true
)

if [ -n "$GENERIC" ]; then
    echo "error: KargoError::Generic is the last resort, not a default" >&2
    printf '%s\n' "$GENERIC" >&2
    echo "       Add a variant that can say what this failure's next step is," >&2
    echo "       with a code(...) and a help(...); see CLAUDE.md." >&2
    status=1
fi

MSRV=$(awk -F'"' '/^rust-version = "/ { print $2; exit }' Cargo.toml)
if [ -z "$MSRV" ]; then
    echo "error: no rust-version in [workspace.package]" >&2
    exit 1
fi

# Every version-looking mention in the README has to be the MSRV: the README
# names it twice today, and a third mention appearing is as likely to drift as
# the two that exist.
STALE=$(grep -nE 'Rust [0-9]+\.[0-9]+' README.md | grep -v "Rust $MSRV" || true)
if [ -n "$STALE" ]; then
    echo "error: README names a Rust version other than the MSRV ($MSRV)" >&2
    printf '%s\n' "$STALE" >&2
    echo "       rust-version and the README prerequisites move together." >&2
    status=1
fi

if [ "$status" -ne 0 ]; then
    exit 1
fi

echo "error conventions: Generic is confined, README agrees on Rust $MSRV" >&2
