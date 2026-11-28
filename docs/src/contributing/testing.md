# Testing

```bash
cargo test --workspace          # everything
cargo test -p kargo-core        # one crate
cargo test -p kargo-resolver nearest   # one test by name substring
```

CI runs the workspace suite on Linux, macOS, and Windows. A test that assumes a
path separator or a home directory layout will fail on one of them.

## Where tests go

The tree currently uses both patterns, and that is a known inconsistency:

- Eighteen files under `crates/*/src/` use inline `#[cfg(test)] mod tests`.
- `kargo-cli`, `kargo-core`, `kargo-toolchain`, and `kargo-util` also have a
  `tests/` directory beside `src/`.

**Follow whichever pattern the crate you are editing already uses.** Do not
convert existing tests as a drive-by — a PR that moves tests and changes behavior
is one nobody can review.

| Location | For |
|---|---|
| `crates/<crate>/src/**` inline | Unit tests of private functions |
| `crates/<crate>/tests/` | Integration tests of a crate's public API |
| `tests/` at the repo root | Cross-crate integration tests |
| `tests/fixtures/` | Sample manifests and mock repository data |
| `tests/projects/` | Whole sample projects for end-to-end runs |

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

`test_` prefix, then what and under which condition:

```rust
#[test]
fn test_parse_manifest_with_flavors() { … }

#[test]
fn test_resolve_conflict_nearest_wins() { … }

#[test]
fn test_manifest_rejects_invalid_semver() { … }
```

A test name should tell you what broke without opening the file.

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

## Platform-specific code

```rust
#[cfg(unix)]
#[test]
fn test_executable_bit_is_set() { … }

#[cfg(windows)]
#[test]
fn test_path_normalization_on_windows() { … }
```

Prefer writing the test for every platform and normalizing paths in the code
under test. A `#[cfg(unix)]` test is one CI matrix leg's worth of coverage.

## Coverage

```bash
cargo llvm-cov --workspace --lcov --output-path lcov.info
```

CI reports to Codecov but does not gate on it. Coverage is a diagnostic — a module
with none is worth a look; a percentage target is worth nothing.

## Next

- [Code Conventions](conventions.md)
- [Contributing to Kargo](index.md)
