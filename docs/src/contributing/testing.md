# Testing

```bash
cargo test --workspace          # everything
cargo test -p kargo-core        # one crate
cargo test -p kargo-resolver nearest   # one test by name substring
```

CI runs the workspace suite on Linux, macOS, and Windows. A test that assumes a
path separator or a home directory layout will fail on one of them.

## Where tests go

One question decides it: **does the test need to reach something that is not
`pub`?**

- **Yes** — it goes inline, in an `#[cfg(test)] mod tests` at the bottom of the
  file that defines the item. A test for a private helper has nowhere else to live.
- **No** — it goes in `crates/<crate>/tests/`, which cargo compiles as a separate
  crate that links yours the way a real consumer does.

That is the whole rule. Reach for "unit versus integration" and you will argue
about the label; ask whether the test needs to see inside the module and you have
an answer in five seconds.

| Location | For |
|---|---|
| `crates/<crate>/src/**` inline | Tests that touch non-`pub` items |
| `crates/<crate>/tests/` | Everything else: public API, fixture-driven cases, CLI behavior |
| `tests/fixtures/` | Sample manifests and mock repository data, shared across crates |
| `tests/projects/` | Whole sample projects, driven by the [end-to-end suite](#end-to-end-runs) |

Two things worth knowing about that table:

The repo root has no test tier. The root `Cargo.toml` is a virtual workspace —
`[workspace]` with no `[package]` — so cargo compiles nothing from a root
`tests/*.rs`. `tests/fixtures/` and `tests/projects/` are data directories read by
crate tests, not test targets. A cross-crate test belongs in the `tests/`
directory of the crate that owns the entry point; CLI-level behavior goes in
`crates/kargo-cli/tests/`, which drives the built binary through `assert_cmd`.

Most modules in this workspace are declared `pub mod`, so a `tests/` test can
reach almost everything. That means the split is about keeping source files
readable and tests honest about the surface they exercise, not about encapsulation
the compiler is enforcing for you.

Do not convert existing tests as a drive-by. A PR that moves tests and changes
behavior is one nobody can review — move them in a PR that does nothing else.
Both conventions are fully converted: nothing in the tree carries a `test_` prefix,
and every inline test mod left in the tree is one that reaches a private helper.

## Fixtures

```text
tests/fixtures/
├── simple-jvm.toml
├── with-flavors.toml
├── with-catalog.toml
├── kmp-compose.toml
├── invalid-missing-name.toml
└── test.kargo.env
```

Each fixture is small and covers one scenario, with a name that says which. A
fixture exercising five features at once tells you nothing when it fails.

## What to cover

| Area | Cases |
|---|---|
| Manifest parsing | Valid and invalid `Kargo.toml`, every section |
| Interpolation | `${env:…}` from `.kargo.env` and the environment, unresolved references |
| Resolution | Transitive graphs, conflicts, scope propagation, exclusions, BOM imports |
| Maven protocol | POM parsing, parent inheritance, metadata parsing, URL layout |
| Version parsing | Semver edge cases, SNAPSHOT handling |
| CLI | Command output, ideally as snapshots |
| Lockfile | Round-trip stability, byte-identical regeneration |

A bug fix should come with a test that fails before it and passes after. That is
the only way to know the fix addresses the reported problem rather than a
neighbor.

## Naming

No `test_` prefix. Name the behavior and the condition it holds under:

```rust
#[test]
fn parse_manifest_with_flavors() { … }

#[test]
fn resolve_conflict_nearest_wins() { … }

#[test]
fn manifest_rejects_invalid_semver() { … }
```

A test name should tell you what broke without opening the file, and `test_`
is five characters that never do. The `#[test]` attribute directly above says
it is a test; inside `#[cfg(test)] mod tests` the module path says it twice;
and in `crates/<crate>/tests/` cargo prints the target name as a header above
that file's results. Prefixing only buries the part of the name that varies.

The rule is deliberately the same in both locations. Naming that depended on
where a test lived would turn every move between the two into a rename, and
tests move — the placement rule above sends them one way the first time
something stops being `pub`.

rustc and cargo drop the prefix in their own suites, so this also keeps the
tree reading like idiomatic Rust rather than like a port from another language.

## Assertions

Always with a message:

```rust
assert_eq!(
    resolved.version, "1.9.21",
    "nearest-wins should pick the depth-1 version"
);

assert!(
    result.is_err(),
    "a manifest without package.name must be rejected"
);
```

For error cases, assert on the message too — an error that fires for the wrong
reason still passes `is_err()`:

```rust
let err = Manifest::parse_toml(input).unwrap_err();
assert!(
    err.to_string().contains("package.name"),
    "error should name the offending key, got: {err}"
);
```

`.unwrap()` in test code is fine. The no-panic rule is about library code.

## Network

Resolution and download tests must not hit the network. Use fixtures and a mock
repository layout under `tests/fixtures/`. A test suite that needs Maven Central
fails on an airplane and flakes in CI.

`kargo audit` is the exception: it queries OSV live, so its tests cover request
construction and response parsing rather than end-to-end behavior.

## End-to-end runs

`crates/kargo-cli/tests/e2e_annotation_processing.rs` is the other exception,
and the only test target that is allowed to be: annotation processing cannot be
mocked into a meaningful test, because the thing under test is whether a real
processor's output lands where the compiler can use it. It builds and runs the
sample projects in `tests/projects/`, so it needs Maven Central, a Kotlin
toolchain, and a JDK.

That makes it opt-in, and `cargo test` skips it with a note:

```bash
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_annotation_processing
```

Each test copies its sample into a temporary directory — including the sample's
`.kargo/` dependency cache, so a developer who has run the samples once pays no
download — and asserts on the generated sources, the stubs, and the program's
own output. Run it after any change to `crates/kargo-compiler/src/plugins/` or
to the annotation-processing phase of `kargo-ops`; `cargo test` alone does not
cover that path.

## Platform-specific code

```rust
#[cfg(unix)]
#[test]
fn executable_bit_is_set() { … }

#[cfg(windows)]
#[test]
fn path_normalization_on_windows() { … }
```

Prefer writing the test for every platform and normalizing paths in the code
under test. A `#[cfg(unix)]` test is one CI matrix leg's worth of coverage.

## Coverage

Coverage gates at **90% line coverage** across the workspace. Reproduce the CI
measurement locally with the same flags the `Coverage` job uses:

```bash
cargo llvm-cov --workspace \
  --ignore-filename-regex '(^|/)tests/' \
  --fail-under-lines 90
```

The `Coverage` job is a required status check, so falling below 90% blocks the
merge. Test targets under `tests/` are excluded — they are test code, not code
under test — and the exclusion is duplicated in `codecov.yml`, so change both
together.

The workspace does not meet this threshold yet, so expect the gate to fail
until it does. `kargo-ops` is by far the largest gap; the
[Codecov dashboard](https://app.codecov.io/gh/dejanradmanovic/kargo) has the
current per-crate figures. Raising coverage toward 90% is the work the gate
exists to prompt, so a pull request that adds tests to a thin module is always
welcome.

Codecov reports the same threshold on each pull request: one comment, updated in
place on every push, plus inline annotations on uncovered lines in Files
Changed. The patch status covers the lines the change touched, which is the
number worth reading on a review — a change that adds uncovered lines is the
case the gate exists to catch.

Treat the percentage as a floor, not a goal. Hitting 90% by testing what is easy
to test is how a suite becomes expensive to maintain and bad at finding bugs; a
module with no coverage at all is still the strongest signal on the report.

## Next

- [Code Conventions](conventions.md)
- [Contributing to Kargo](index.md)
