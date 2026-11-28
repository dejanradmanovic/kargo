# kargo-resolver

The dependency resolution algorithm. Fetches metadata through `kargo-maven` and works in
`kargo-core` types. See the root `CLAUDE.md` for workspace-wide rules.

## Maven Semantics

Resolution must honor the Maven protocol rules in `crates/kargo-maven/CLAUDE.md` — read that
file when touching resolution behavior. The parts that bite most often here:

- **Version ranges** (`[1.0,2.0)`) and `<release>`/`<latest>` from `maven-metadata.xml`.
- **`<dependencyManagement>` and BOM imports** (`<scope>import</scope>`) constrain versions
  without adding edges.
- **`<exclusions>`** must be respected and propagated down the transitive closure.
- **`<optional>true</optional>`** means do not pull transitives.
- **Gradle module metadata** — prefer a sibling `.module` file over the POM for variant-aware
  resolution; essential for KMP artifacts. Fall back to the POM if parsing fails.
- **SNAPSHOT** versions re-check on every build unless `--offline`.

## Determinism

Resolution output feeds the lockfile, so ordering must be stable across runs: prefer `BTreeMap`
over `HashMap`, and sort explicitly before emitting. Graph dumps and diagnostics should be
deterministic too, so they diff cleanly in tests.

## Testing

Cover transitive dependencies, version conflicts, scope propagation, and exclusions. Name tests
for the behavior under test, with no `test_` prefix, e.g. `resolve_conflict_nearest_wins`.
