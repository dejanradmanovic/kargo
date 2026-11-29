# Code Conventions

The rules CI enforces, and the ones it cannot.

## Errors

`thiserror` for error *types* in library crates, `miette` for user-facing
*reporting* with context and help text.

```rust
return Err(KargoError::Manifest {
    message: format!("package.version '{v}' is not valid semver"),
}
.into());
```

**No `.unwrap()` or `.expect()` in library code** — anything outside
`kargo-cli`. Use `?`, or return a `Result`. In `kargo-cli`, `.expect()` is
acceptable only in `main()` setup.

This is not pedantry. A panic in a build tool prints a Rust backtrace at someone
debugging their Kotlin project, which tells them nothing and looks like a crash
rather than a message.

Add context when propagating:

```rust
let content = std::fs::read_to_string(path)
    .map_err(|e| KargoError::Manifest {
        message: format!("Failed to read {}: {e}", path.display()),
    })?;
```

An error message should name the file, the key, or the coordinate at fault.
"Invalid manifest" is not an error message.

## Logging

`tracing` macros only — `info!`, `debug!`, `warn!`, `error!`.

**Never `println!` or `eprintln!` for diagnostics in library code.** `println!` is
correct in `kargo-cli` command handlers, where the point is user-facing output.

```rust
tracing::debug!("fingerprint miss for unit {}", unit.name);
tracing::warn!("Failed to remove {}: {e}", path.display());
```

```bash
RUST_LOG=debug cargo run -- build
```

## API design

```rust
// Good
pub fn load(path: &Path, name: &str) -> miette::Result<Manifest>

// Avoid: forces the caller to allocate
pub fn load(path: PathBuf, name: String) -> miette::Result<Manifest>
```

- `&str` over `String`, `&Path` over `PathBuf`, when ownership is not needed.
- `impl Into<String>` or `impl AsRef<Path>` for builder-style APIs.
- Return owned types — `String`, `PathBuf`, `Vec`.

## Types

**`BTreeMap`, not `HashMap`**, wherever ordering is observable: manifests,
lockfiles, anything serialized. This is what makes `Kargo.lock` byte-stable
across runs and `kargo add` produce a one-line diff.

Derive `Debug, Clone, Serialize, Deserialize` on public data types.

`#[serde(rename_all = "kebab-case")]` for TOML field names, or per-field
`#[serde(rename = "…")]`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetConfig {
    #[serde(default, rename = "java-target")]
    pub java_target: Option<String>,
}
```

Use `#[serde(default)]` liberally. Every optional manifest section should be
omittable.

## Dependencies

All external versions live in the workspace `[workspace.dependencies]`:

```toml
# Cargo.toml (workspace root)
[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
```

```toml
# crates/kargo-core/Cargo.toml
[dependencies]
serde.workspace = true
```

**Never pin a version in an individual crate manifest.** One version per
dependency across the workspace, or Cargo resolves two and the binary grows.

A new dependency is worth justifying in the PR description. Every one is a
supply-chain surface, a compile-time cost, and a potential MSRV bump — a
dependency bump can raise the Rust floor and make the workspace refuse to build,
in which case `rust-version` and the README prerequisites move together.

## Documentation comments

Public items get a doc comment. Modules get a `//!` header saying what the module
is for.

```rust
//! Target-agnostic compiler dispatch.
//!
//! Adding a new target backend requires implementing `TargetCompiler` and
//! registering it here — zero changes to the build orchestration layer.
```

Explain *why* where the code cannot. The existing `defaults.rs` is the model: each
constant carries the reasoning for its value, so the next person bumping it knows
what the constraint actually was.

## Formatting and lint

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Both are hard CI gates. Default `rustfmt` settings; no local overrides.

Silencing a clippy lint needs a reason:

```rust
#[allow(clippy::too_many_arguments)] // mirrors the CLI flag surface
```

## Commit messages

[Conventional Commits](https://www.conventionalcommits.org/):

```text
<type>(<scope>): <description>

[optional body]
```

**Types:** `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `perf`. There is
no `ci` or `build`: `chore` covers build configuration, dependencies and CI.

**Scopes** are crate names minus the `kargo-` prefix: `cli`, `core`, `ops`,
`maven`, `resolver`, `compiler`, `plugin`, `lint`, `toolchain`, `util`. Omit the
scope for workspace-wide changes. Dependabot adds two of its own, `deps` and
`deps-dev`, configured in `.github/dependabot.yml`.

```text
feat(core): add flavor and variant types to manifest parsing
fix(maven): handle missing checksum in POM metadata
refactor(resolver): extract conflict resolution into its own module
docs: restructure the book around task-oriented guides
chore: update workspace dependencies
```

Write the subject in the imperative mood and keep it under about 72 characters.
The body is where "why" belongs.

### How it is enforced

`scripts/check-conventional-subject.sh` is the one implementation of the rule
above. It reads the scope list out of `[workspace].members`, so adding a crate
does not also mean editing the checker. Two things call it:

| | Checks | When |
|---|---|---|
| `.githooks/commit-msg` | the message you are writing | `git commit` |
| `.github/workflows/conventions.yml` | the pull request title | opened, edited, pushed to |

The pull request title is the one that matters. Pull requests here are
squash-merged, so the title — not your local commit subjects — becomes the commit
that lands on `main`, and that is what [the changelog](releasing.md) is generated
from. A title that fails the check can be fixed in place; editing it re-runs the
check without needing an empty push.

Run it yourself on anything:

```bash
scripts/check-conventional-subject.sh --subject "feat(core): add flavors"
```

`Revert "..."` titles pass as-is, since GitHub quotes a subject that already
passed once.

## Next

- [Testing](testing.md)
- [Crate Architecture](architecture.md)
- [Cutting a Release](releasing.md)
