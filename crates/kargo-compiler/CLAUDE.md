# kargo-compiler

Kotlin compiler invocation, build cache, incremental builds, unit graph, job queue. Gets compiler
paths from `kargo-toolchain`. See the root `CLAUDE.md` for workspace-wide rules.

## Annotation Processing Smoke Tests

After **any** change to KSP or KAPT logic — `src/plugins/ksp.rs`, `src/plugins/kapt.rs`,
`src/plugins/mod.rs`, or `kargo-ops/src/ops_build.rs` — build and *run* both sample projects
before considering the work done:

```bash
cargo build
cd tests/projects/ksp-sample  && ../../../target/debug/kargo run
cd tests/projects/kapt-sample && ../../../target/debug/kargo run
```

Both must exit 0 and produce the expected output. If either fails, investigate and fix before
proceeding — `cargo test` alone does not cover this path.
