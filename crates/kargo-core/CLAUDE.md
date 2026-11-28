# kargo-core

Data types, parsing, and serialization for the `Kargo.toml` manifest format. No I/O beyond
reading config files; no async, no network. See the root `CLAUDE.md` for workspace-wide rules.

## Kargo.toml Field Naming

- Kebab-case for all TOML keys (`java-target`, `build-config`, `max-line-length`).
- Map to snake_case Rust fields with `#[serde(rename = "kebab-name")]`, or
  `#[serde(rename_all = "kebab-case")]` on the struct.

## Adding a Config Field

1. Add it to the appropriate struct in `src/manifest.rs`.
2. Mark it `#[serde(default)]` if optional, so existing `Kargo.toml` files stay valid.
3. Add it to the manifest reference at `docs/src/reference/manifest.md`.
4. If it supports `${env:...}` interpolation, document that.

## Validation

- Version strings must be valid semver.
- Target names must match the `KotlinTarget` enum in `src/target.rs`.
- Dependency shorthand must parse as `group:artifact:version`.
- Hook names must match known lifecycle phases.

## Property Interpolation

- `${env:VAR}` reads from `.kargo.env` or the process environment.
- Interpolation happens at manifest load time.
- Unresolved references must produce a clear error, never a silently empty string. `kargo publish`
  hard-fails on them.
- Values that need to be baked into the app belong in `Kargo.toml` directly, e.g.
  `[flavors.*.build-config]`.

## Format Preservation

- Use `toml_edit`, not `toml`, when modifying `Kargo.toml` programmatically (e.g. `kargo add`).
- Preserve comments and formatting when editing.
- Insert new dependencies in alphabetical order within their section.
