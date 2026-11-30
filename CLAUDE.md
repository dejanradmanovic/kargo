# Kargo

A fast, modern build and dependency management tool for Kotlin, written in Rust. Replaces
Gradle's complexity with a single declarative `Kargo.toml` manifest while staying compatible
with the Maven ecosystem.

Converted from `.cursor/rules/` — those files are kept in sync for Cursor users. Crate-specific
rules live in nested `CLAUDE.md` files under `crates/*/` and load when you work in that crate.

## Commands

```bash
cargo build                                       # build all crates
cargo test --workspace                            # run all tests
cargo clippy --workspace --all-targets -- -D warnings   # lint (CI gate)
cargo fmt --all -- --check                        # format check (CI gate)
cargo run -- new my-app                           # exercise the CLI
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_sample_projects          # end-to-end builds
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_annotation_processing    # end-to-end KSP/KAPT
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_reporting_commands      # end-to-end check/tree/run
```

CI runs `test` (macos/windows), `e2e` (ubuntu only), `fmt`, `clippy`, and `coverage`
with `RUSTFLAGS: -Dwarnings` on `dtolnay/rust-toolchain@stable`. There is no separate `check`
job: `cargo clippy --all-targets` performs the same type-check, so a compile error fails
Clippy. There is no ubuntu `test` leg either: `coverage` runs `cargo llvm-cov --workspace`
there, which executes the same tests, and the workspace has no doc tests for an instrumented
run to miss. Clippy and fmt are hard gates — run both before pushing. So is coverage: the
`coverage` job fails below 85% line coverage across the workspace, measured with test targets
under `tests/` excluded. Codecov's `patch` status is held at 90% instead: the workspace sits at
the project number, but lines a change touches are expected to be covered, which ratchets new
code up without blocking on the existing gap.

`e2e` is the one job on a single OS. It builds the sample projects in `tests/projects/` with a
real toolchain — Maven Central, a downloaded Kotlin compiler, a pinned JDK 21 — so running it
on the three-OS matrix would triple the slowest and most environment-dependent leg for little
extra signal. It is also the only job that needs a JDK and a dependency cache of its own; see
the Testing section below and `docs/src/contributing/testing.md` for how it is warmed.

Only `main` writes the Rust build cache (`save-if` on `Swatinem/rust-cache`). A pull request
restores from main's cache but never saves its own, because a cache written on a pull request
ref is unreadable from any other ref and only evicts the shared entries. If you add a job that
compiles, carry the same `save-if` over.

The MSRV lives in `[workspace.package].rust-version` — check there for the current floor rather
than trusting a number quoted elsewhere. Dependency versions are the binding constraint: a dep
bump can raise the floor and make the workspace refuse to build, so update `rust-version` and
the README Prerequisites together when it moves.

## Crate Architecture

Dependency direction (arrows mean "depends on"):

```
kargo-cli -> kargo-ops -> kargo-core
                       -> kargo-resolver -> kargo-maven -> kargo-core
                       -> kargo-compiler -> kargo-toolchain
                                         -> kargo-core
                       -> kargo-lint     -> kargo-core
                       -> kargo-plugin   -> kargo-core
All crates -> kargo-util (shared utilities)
```

| Crate | Responsibility |
|---|---|
| `kargo-util` | Error types, FS helpers, process spawning, hashing, progress bars. No domain logic. |
| `kargo-core` | Data types only (Manifest, Package, Workspace, Target, SourceSet, Dependency, Flavor, Variant, Profile, Config, Lockfile, VersionCatalog, Properties) plus parsing and serialization. No I/O beyond reading config files. |
| `kargo-maven` | Maven repository protocol: POM parsing, metadata.xml, artifact download, checksums, auth, publishing. |
| `kargo-resolver` | Dependency resolution algorithm. Uses kargo-maven for metadata. |
| `kargo-compiler` | Kotlin compiler invocation, build cache, incremental builds, unit graph, job queue. |
| `kargo-toolchain` | Kotlin/JDK download, version management, SDK discovery. No domain logic beyond toolchain management. |
| `kargo-plugin` | Plugin system: Rhai scripting, subcommand discovery, hook dispatch. |
| `kargo-lint` | Lint engine and formatter. Tree-sitter Kotlin parsing, rule execution. |
| `kargo-ops` | High-level operations wiring multiple crates together. One function per CLI command. Depends on everything except kargo-cli. |
| `kargo-cli` | Binary entry point. Clap parsing, delegates to kargo-ops. No business logic. |

Hard constraints:

- Never add a dependency from `kargo-core` to another `kargo-*` crate, except `kargo-util`.
- Never add a dependency from `kargo-util` to another `kargo-*` crate.
- `kargo-cli` depends only on `kargo-ops`, `kargo-core`, and `kargo-util`.
- Keep `kargo-core` free of async code and network I/O.
- If you need a new crate, discuss the boundary first.

## Rust Conventions

**Error handling**

- `thiserror` for error type definitions in library crates; `miette` for user-facing reporting
  with context and help text.
- Every `KargoError` variant carries a `code(...)` and, where there is a next step, a `help(...)`
  that names it: the file to open, the command to run, the tool that is missing. Add a variant
  when it can say something the message cannot; `Generic` is the last resort and there are no
  uses of it left in `crates/*/src`.
- `KargoError::exit_code` maps a failure onto the process exit status, and those codes are a
  documented interface (see the command reference). A new variant must be classified there.
- Never `.unwrap()` or `.expect()` in library code (anything other than `kargo-cli`) — use `?`
  or return `Result`. In `kargo-cli`, `.expect()` is acceptable only in `main()` setup.
- Propagate with `?`; add context via `.map_err()` or miette's `.wrap_err()`.

**Logging and output**

- Use `tracing` macros (`info!`, `debug!`, `warn!`, `error!`) for diagnostics. The subscriber
  writes them to stderr.
- All user-facing output goes through `kargo_util::ui`, in library crates and in `kargo-cli`
  alike. It owns verbosity (`-q`/`-v`), colour (`--color`), and ASCII fallback for glyphs, so a
  raw `println!` silently opts out of all three. Use `status`/`status_info` for action lines,
  `status_success`/`status_warn`/`status_error` for terminal states, `note`/`detail` for
  continuation lines, and `data` for output a caller may pipe.
- Stream split: `ui::data` is the only one that writes to stdout, which is reserved for
  pipeable output. Everything else goes to stderr.
- A glyph marks a command's last line, not every line. On every line it stops meaning anything.
- There are no raw `println!` call sites left in `crates/*/src`. A new one is a regression, not a
  style choice. The two exceptions both live behind `ui`: `ui::diagnostic` keeps a compiler
  diagnostic in the shape editors parse, and `ui::relay_stdout`/`relay_stderr` pass a child
  process's own output through untouched.

**API design**

- Prefer `&str` over `String` and `&Path` over `PathBuf` in parameters when ownership isn't needed.
- Use `impl Into<String>` or `impl AsRef<Path>` for builder-pattern APIs.
- Return owned types (`String`, `PathBuf`, `Vec`) from functions.

**Types**

- `BTreeMap` over `HashMap` wherever deterministic ordering matters (manifests, lockfiles,
  serialization).
- Derive `Debug, Clone, Serialize, Deserialize` on public data types.
- `#[serde(rename_all = "kebab-case")]` for TOML field names.

**Dependencies**

- All external versions live in the workspace `[workspace.dependencies]`; individual crates
  reference them with `.workspace = true`. Never pin a version in an individual crate manifest.

## Testing

**Placement.** One question decides it: does the test need to reach something that is not
`pub`? If yes, it goes inline in an `#[cfg(test)] mod tests` in the file defining the item. If
no, it goes in `crates/<crate>/tests/`, which cargo compiles as a separate crate linking yours
the way a real consumer does.

The tree matches this now. The handful of files under `crates/*/src/` that keep an inline test
mod are each there because the tests reach a private helper; `grep -rl "mod tests" crates/*/src`
lists them. Everything else lives in `crates/<crate>/tests/`, so that is where a new test goes
unless it genuinely needs private access.

- The repo root has no test tier. The root `Cargo.toml` is a virtual workspace, so cargo
  compiles nothing from a root `tests/*.rs`. A cross-crate test belongs in the `tests/`
  directory of the crate owning the entry point; CLI behavior goes in `crates/kargo-cli/tests/`
  via `assert_cmd`.
- Fixtures (sample manifests, mock Maven repos): `tests/fixtures/` — small, each focused on one
  scenario, named descriptively (`simple-jvm.toml`, `with-flavors.toml`,
  `invalid-missing-name.toml`). A data directory, not a test target.
- Sample projects for end-to-end runs: `tests/projects/` (`jvm-sample`, `ksp-sample`,
  `kapt-sample`, `mixed-ap-sample`), driven by two targets that share the harness in
  `crates/kargo-cli/tests/support/`: `e2e_sample_projects` covers the plain build path
  (artifacts, the build cache, `--release`, `clean`, `run`, `test`, and that every sample
  regenerates its committed lockfile byte for byte), `e2e_annotation_processing` covers KSP
  and KAPT. They are the only tests allowed to touch the network, and they are opt-in:
  `KARGO_E2E=1 cargo test -p kargo-cli --test e2e_sample_projects`. `cargo test` skips them
  with a note. CI runs both in the `End-to-end` job on one ubuntu leg, warming
  `tests/projects/*/.kargo` with `kargo fetch` and caching it with `~/.kargo`.
- A sample project under `tests/projects/` is a test input, not a scratch pad: changing one
  changes what CI asserts, so commit the regenerated `Kargo.lock` with it.

**What to cover**

- Manifest parsing, valid and invalid `Kargo.toml`
- Environment interpolation (`${env:...}` substitution)
- Dependency resolution: transitive deps, conflicts, scope propagation, exclusions
- Maven protocol: POM parsing, metadata parsing, URL layout construction
- CLI commands: snapshot testing for output
- Version parsing: semver edge cases

**Naming and assertions**

- Descriptive names with no `test_` prefix: `parse_manifest_with_flavors`,
  `resolve_conflict_nearest_wins`. The `#[test]` attribute above the function
  already says it is a test, and the rule is the same in both locations so that
  moving a test between them is never also a rename. The tree matches this now —
  no test carries the prefix, so don't reintroduce it.
- `assert_eq!(actual, expected, "descriptive message")` and `assert!(condition, "what went wrong")`.
- For error cases assert `result.is_err()` and verify the message.

## Commit Style

Conventional Commits:

```
<type>(<scope>): <description>

[optional body]
```

Types: `feat`, `fix`, `refactor`, `docs`, `test`, `chore`, `perf`. There is deliberately no
`ci` or `build` — `chore` covers build configuration, dependencies and CI. Two commits on
`main` predate the gate and use `ci:`; that is history, not a precedent.

Scopes are crate names minus the `kargo-` prefix: `cli`, `core`, `ops`, `maven`, `resolver`,
`compiler`, `plugin`, `lint`, `toolchain`, `util`. Omit the scope for workspace-wide changes.
Dependabot contributes `deps` and `deps-dev`, set via `commit-message.prefix` in
`.github/dependabot.yml`.

This is enforced, not advisory. `scripts/check-conventional-subject.sh` is the single
implementation — it derives the scope list from `[workspace].members`, so a new crate needs no
edit there — and it is called from two places: `.githooks/commit-msg` on the message being
written, and the `conventions` workflow on the pull request title. The title is the one that
counts: pull requests are squash-merged, so the title becomes the subject on `main` and the
line the changelog is generated from.

```
feat(core): add flavor and variant types to manifest parsing
fix(maven): handle missing checksum in POM metadata
refactor(resolver): extract conflict resolution into separate module
chore: update workspace dependencies
```

## Releases

Do not hand-edit `[workspace.package].version`, `CHANGELOG.md`, or push a tag. On every merge
to `main`, `release-plz release-pr` opens or updates one long-lived pull request carrying the
next version and the accumulated changelog; merging it pushes the tag, and `release.yml` builds
the five platform binaries and creates the release with that changelog section as its body.

`release-plz.toml` holds the configuration, and every non-obvious setting in it is commented
with what breaks without it. The two load-bearing facts: all ten crates share one
`version_group` so the single workspace version is preserved, and `git_tag_name` is
`v{{ version }}` because `release.yml` triggers on `push: tags: ["v*"]`.

Both release jobs skip with a warning unless a `RELEASE_PLZ_TOKEN` secret exists — a tag pushed
with the default `GITHUB_TOKEN` cannot trigger `release.yml`, so it would produce a release with
no binaries and no error. Full process in `docs/src/contributing/releasing.md`.
