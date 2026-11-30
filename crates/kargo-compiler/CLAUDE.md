# kargo-compiler

Kotlin compiler invocation, build cache, incremental builds, unit graph, job queue. Gets compiler
paths from `kargo-toolchain`. See the root `CLAUDE.md` for workspace-wide rules.

## Annotation Processing

KSP and KAPT logic — `src/plugins/ksp.rs`, `src/plugins/kapt.rs`, `src/plugins/mod.rs`, and
`kargo-ops/src/ops_build.rs` — is covered by `e2e_annotation_processing`, which builds and
*runs* `kapt-sample` (Dagger through KAPT) and `mixed-ap-sample` (KAPT and KSP in one build).
CI runs it on every pull request, so a break there fails the pull request.

It is opt-in locally because it needs Maven Central, a Kotlin toolchain, and a JDK, and
`cargo test` alone does not reach this path. To run it, or to drive a sample by hand:

```bash
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_annotation_processing
cd tests/projects/kapt-sample && ../../../target/debug/kargo run
```

A sample must exit 0 and produce the expected output.
