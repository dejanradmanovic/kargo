# kargo-compiler

Kotlin compiler invocation, build cache, incremental builds, unit graph, job queue. Gets compiler
paths from `kargo-toolchain`. See the root `CLAUDE.md` for workspace-wide rules.

## Annotation Processing Smoke Tests

After **any** change to KSP or KAPT logic — `src/plugins/ksp.rs`, `src/plugins/kapt.rs`,
`src/plugins/mod.rs`, or `kargo-ops/src/ops_build.rs` — run the end-to-end suite, which
builds and *runs* the sample projects:

```bash
cargo build
KARGO_E2E=1 cargo test -p kargo-cli --test e2e_annotation_processing
```

It is opt-in because it needs Maven Central, a Kotlin toolchain, and a JDK; `cargo test`
alone does not cover this path. Three samples back it: `ksp-sample` (Koin through KSP),
`kapt-sample` (Dagger through KAPT), and `mixed-ap-sample` (both in one build). To drive
one by hand:

```bash
cd tests/projects/kapt-sample && ../../../target/debug/kargo run
```

Each must exit 0 and produce the expected output. If one fails, investigate and fix before
proceeding.
