# Shared helpers for Kargo's git hooks. Sourced by the hooks, not executed.
#
# The hooks mirror the gates in .github/workflows/ci.yml so that failures show
# up locally instead of in CI. They deliberately do not set `RUSTFLAGS=-Dwarnings`
# the way CI does: a different RUSTFLAGS value invalidates the local cargo cache
# and would force a full rebuild on every commit. `cargo clippy ... -D warnings`
# already denies warnings for the lint pass.

# Returns 0 (and prints a note) when hooks are disabled via KARGO_SKIP_HOOKS=1.
hook_skipped() {
    if [ "${KARGO_SKIP_HOOKS:-0}" = "1" ]; then
        printf '%s: skipped (KARGO_SKIP_HOOKS=1)\n' "$1"
        return 0
    fi
    return 1
}

# Move to the workspace root so cargo picks up the workspace Cargo.toml.
enter_repo_root() {
    root=$(git rev-parse --show-toplevel) || exit 1
    cd "$root" || exit 1
}

require_cargo() {
    if ! command -v cargo >/dev/null 2>&1; then
        printf 'error: cargo was not found on PATH. Install Rust: https://rustup.rs/\n' >&2
        exit 1
    fi
}

# run_step <label> <fix-hint> <command> [args...]
# Runs the command, reporting the label and, on failure, how to fix it.
run_step() {
    label=$1
    hint=$2
    shift 2

    printf '\n==> %s\n' "$label"
    if "$@"; then
        return 0
    fi

    printf '\n%s FAILED\n' "$label" >&2
    if [ -n "$hint" ]; then
        printf '    fix: %s\n' "$hint" >&2
    fi
    return 1
}
