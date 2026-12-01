# Incremental Compilation

> **Status:** 🟢 Fingerprint-based unit skipping, the local build cache, and within-unit incremental compilation all work. ⚪ The unit graph is not built yet, so every main source set is one unit.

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

> **Status:** 🟢 On by default where it can run, ⚪ and still young. A build it
> cannot serve compiles the way it always did.

The `kotlinc` launcher cannot compile incrementally. Its
`-Xenable-incremental-compilation` flag writes no state and changes nothing,
because the mechanism lives a layer up, in the Build Tools API that Gradle's
Kotlin plugin drives. Under that launcher a one-file edit recompiles the whole
source set, and the only thing between you and that is the fingerprint: either
the build is a no-op, or it is a full compile.

So Kargo compiles through the API instead. The compiler tracks which
declarations changed and which files referenced them, and recompiles that set:
on a 400-file project, editing one file recompiles one file rather than 400.
What is left of the wall clock is JVM and compiler startup, which is a separate
missing piece ([#219](https://github.com/dejanradmanovic/kargo/issues/219)).

**What it costs.** The API is published as its own artifacts rather than shipped
in the Kotlin distribution, so the first build on a Kotlin version downloads
them — about 60MB, mostly the embeddable compiler — into the artifact cache,
once per version. `kargo fetch` keeps them from being pruned once they are
there.

**When it does not apply.** Kotlin before 2.4, whose API is of an earlier
shape, and targets other than the JVM and Android. Those compile with `kotlinc`
and say so only under `-v`: it is not a failure, and a warning on every build
would be noise nobody can act on.

**Turning it off.** One line, and the behaviour is exactly what it was:

```toml
# ~/.kargo/config.toml
[build]
compiler-backend = "cli"
```

```bash
KARGO_COMPILER_BACKEND=cli kargo build   # for one build
```

**What Kargo owns.** The dependency tracking is the compiler's. Kargo keeps the
state directory, `.kargo/incremental/<target>/<profile>/<unit>/`, across builds
and discards it when it can no longer be reasoned about:

| Discarded when | Why |
|---|---|
| The settings hash changed | A new compiler version, classpath or argument list. The same hash the fingerprint's fast path uses, so the two cannot disagree about what a setting is |
| The output directory is empty or gone | `kargo clean`, or a hand-deleted `build/`. The caches name classes that are no longer there |
| The build cache restored the output | Those classes are another build's, and nothing in the state could notice |

**When it cannot run.** Anything that stops the backend after it was a
candidate — jars that will not fetch, a JDK with no `javac`, an API that moved —
is a warning, and the build goes on with `kotlinc`. The backend is not allowed
to be the reason a build fails, so the worst case is the speed you had before.
That is also what makes it safe as a default: there is no state in which a
project stops building because of it.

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
| `compiler-backend = "cli"`, or a project the default backend cannot serve | Expected: the `kotlinc` launcher has no within-unit incremental compilation. See [Within a unit](#within-a-unit) |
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
