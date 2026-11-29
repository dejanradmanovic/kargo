# Contributing to Kargo

Kargo is pre-1.0 and there is a lot to build. This section is for people working
on Kargo itself; if you are *using* Kargo, start at
[Getting Started](../getting-started/installation.md).

## Setting up

| Requirement | Notes |
|---|---|
| **Rust 1.91 or newer** | The floor is `[workspace.package].rust-version` in `Cargo.toml`. Install via [rustup](https://rustup.rs). |
| **Git** | |
| **A JDK** | Only for end-to-end tests that actually compile Kotlin. |

```bash
git clone https://github.com/dejanradmanovic/kargo.git
cd kargo
cargo build
cargo test --workspace
cargo run -- new /tmp/scratch-app     # exercise the CLI
```

The Rust floor moves when a dependency bump requires it. If `cargo build`
complains about an unsupported feature, run `rustup update stable` before
anything else.

## Enable the git hooks

Once per clone:

```bash
git config core.hooksPath .githooks
```

| Hook | Runs | Warm-cache cost |
|---|---|---|
| `commit-msg` | the [subject convention](conventions.md#commit-messages) | instant |
| `pre-commit` | `cargo fmt --check`, `cargo clippy -- -D warnings` | ~10s |
| `pre-push` | the above plus `cargo test --workspace` | ~25s |

They run the same gates as CI, so failures surface before a pull request does.

- Bypass once with `--no-verify`, or set `KARGO_SKIP_HOOKS=1`.
- Formatting is **checked, not applied** — the hooks never rewrite your files. Run
  `cargo fmt --all` yourself.
- The checks see the working tree, not the staged snapshot, so a failure can come
  from unstaged work in progress.
- They call plain `cargo`, honoring `rustup`'s toolchain selection. Set
  `RUSTUP_TOOLCHAIN` if this repo needs a non-default toolchain.

## The CI gates

Every pull request must pass:

```bash
cargo check --workspace --all-targets
cargo test --workspace                              # on Linux, macOS, Windows
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

CI runs with `RUSTFLAGS: -Dwarnings` on `dtolnay/rust-toolchain@stable`. Clippy
and fmt are hard gates — run both before pushing. Coverage is a hard gate too:
`cargo-llvm-cov` measures the workspace and the job fails below 90% line
coverage. See [Testing](testing.md#coverage).

## Finding something to work on

[Implementation Status](../status.md) is the map. Anything marked ⚪ is unbuilt,
and the ones with the clearest specs are the easiest places to start:

- `kargo lint` and `kargo fmt` — the crates are scaffolded and the
  [rule set](../reference/lint-rules.md) is specified
- `kargo publish` — the Maven protocol is already implemented for reading
- Hook dispatch — `[hooks]` parses, and the
  [hook points](../guide/plugins.md#hook-points) are defined
- Wiring flavors into the build path — types and `BuildConfig` generation exist

Open an issue before starting something large, so two people do not build the
same thing twice.

## Pull requests

1. Branch descriptively: `feat/resolver-nearest-wins`, `fix/core-empty-sourceset`.
2. Follow the [code conventions](conventions.md) and [testing
   conventions](testing.md).
3. Run the CI gates locally.
4. Update the docs in the same PR — including
   [Implementation Status](../status.md) if you changed what works.
5. Write a [conventional commit](conventions.md#commit-messages) subject — and
   give the *pull request* the same form. It is squash-merged, so the title is
   what lands on `main`, and a CI check enforces it.

A PR that implements a documented feature should flip its status marker. A PR that
changes documented *behavior* should change the documentation. Both live in this
repository, so there is no excuse for them to drift.

## Development tips

```bash
cargo test -p kargo-core              # one crate
cargo test -p kargo-resolver resolve  # one test by name
RUST_LOG=debug cargo run -- build     # internal tracing output
cargo build --release                 # target/release/kargo
cargo run -- --help
```

To try your build against a real project:

```bash
cargo install --path crates/kargo-cli --force
cd /path/to/a/kotlin/project
kargo build -v
```

## Where to look next

- [Crate Architecture](architecture.md) — which crate owns what, and the
  dependency rules
- [Code Conventions](conventions.md) — error handling, logging, API style
- [Testing](testing.md) — where tests go and what to cover
- [Cutting a Release](releasing.md) — how a version, a changelog and a tag happen
- [Working on the Docs](docs.md) — building the docs site locally
