# Incremental Compilation

> **Status:** 🟢 Implemented — fingerprint-based unit skipping and the local build cache both work.

Why a second `kargo build` finishes in milliseconds.

## Fingerprints

Before compiling a [unit](../reference/glossary.md#compilation-unit), Kargo hashes
everything that could change its output:

| Input | Why it matters |
|---|---|
| Source file contents | The obvious one |
| Resolved dependency set | A new library version changes what compiles |
| Compiler arguments | Including profile `compiler-args` |
| Compiler version | Two Kotlin versions produce different bytecode |
| Target | Same sources, different output |
| Generated inputs | `BuildConfig`, KSP and KAPT output |

Equal fingerprint, no compile. Different fingerprint, compile.

Fingerprints are stored in `.kargo/fingerprints/`, outside `build/`, so a partial
clean does not destroy them. `kargo clean` removes both.

Note that contents are hashed, not timestamps. Touching a file without changing
it does not trigger a rebuild, and `git checkout` moving a file back to a previous
state restores a hit rather than a miss.

## The unit graph

A build is a directed graph of units. Edges mean "must finish first" — a JVM unit
waits for the `commonMain` unit it depends on.

```mermaid
graph LR
    COMMON["commonMain"] --> JVM["jvmMain"]
    COMMON --> IOS["iosMain"]
    COMMON --> JS["jsMain"]
    JVM --> JVMTEST["jvmTest"]
    COMMON --> COMMONTEST["commonTest"]
```

Two consequences: units with no path between them compile in parallel, up to
`KARGO_JOBS`; and a change to `commonMain` invalidates everything downstream,
while a change to `jvmMain` invalidates only `jvmMain` and `jvmTest`.

That asymmetry is worth knowing when a build feels slower than it should. Code
that changes often sits better in a platform source set than in `commonMain`.

## Three levels of avoidance

In order of how often they save you time:

**1. Fingerprint hit.** Nothing to do. This is the no-op build.

**2. Build cache hit.** The fingerprint is new to this working tree, but the
output is in the [build cache](../guide/build-cache.md) from a previous build —
another branch, a `git bisect` step, a pre-`clean` build. Restore instead of
compile.

**3. Compile.** Actually invoke the compiler, then store the output in the cache
keyed by the fingerprint.

## Within a unit

Beyond skipping whole units, Kargo passes the Kotlin compiler's own incremental
compilation state so that a one-file change in a large unit does not recompile
every file in it. The compiler tracks which declarations changed and which files
depend on them.

This is the Kotlin compiler's mechanism, not Kargo's. Kargo's job is to preserve
the state directory across builds and invalidate it when something it cannot
reason about — a compiler version change, a classpath change — makes it unsafe.

## Correctness over speed

The fingerprint deliberately includes inputs that rarely change, such as the
compiler version and the full argument list. Hashing more than strictly necessary
costs a few milliseconds and makes a stale hit impossible.

So reaching for `kargo clean` should never be the fix for a wrong build. If a
clean build differs from an incremental one, that is a bug worth
[filing](https://github.com/dejanradmanovic/kargo/issues) with both `-v` outputs.

## When everything recompiles anyway

| Cause | Fix |
|---|---|
| `.kargo/fingerprints/` deleted between builds | Include it in the CI cache |
| A hook rewriting a source file every run | Make the hook idempotent |
| Generated code containing a timestamp | Remove it — it changes the hash every build |
| `kargo update` ran | Expected: the dependency set is an input |
| A profile's `compiler-args` changed | Expected |
| The Kotlin version changed | Expected |

```bash
kargo build --timings
kargo build -v        # shows which units missed and why
```

## Next

- [The Build Cache](../guide/build-cache.md)
- [Build Lifecycle](lifecycle.md)
- [Building and Running](../guide/building.md)
