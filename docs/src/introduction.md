<div class="k-hero">
  <img class="k-hero-logo" src="assets/kargo-mark.svg" alt="" width="56" height="56">
  <span class="k-hero-eyebrow">Pre-1.0 &middot; <b>Phase 5 in progress</b></span>

# Kargo

  <p class="k-hero-lede">
    A build and dependency management tool for Kotlin, written in Rust.
    One declarative <code>Kargo.toml</code> describes your whole project,
    and a single native binary builds it.
  </p>
  <div class="k-hero-actions">
    <a class="k-btn k-btn-primary" href="getting-started/installation.html">Get started &rarr;</a>
    <a class="k-btn k-btn-ghost" href="status.html">Implementation status</a>
  </div>
</div>

<div class="k-cards">
  <a class="k-card" href="getting-started/first-project.html">
    <span class="k-card-icon">◆</span>
    <span class="k-card-title">Your first project</span>
    <p>Scaffold, run, add a dependency, and ship a release build in ten minutes.</p>
  </a>
  <a class="k-card" href="guide/manifest.html">
    <span class="k-card-icon">▦</span>
    <span class="k-card-title">Using Kargo</span>
    <p>Task-oriented guides: dependencies, builds, tests, multiplatform, CI.</p>
  </a>
  <a class="k-card" href="reference/commands.html">
    <span class="k-card-icon">▤</span>
    <span class="k-card-title">Reference</span>
    <p>Every command, manifest key, target, and environment variable.</p>
  </a>
  <a class="k-card" href="guide/from-gradle.html">
    <span class="k-card-icon">↔</span>
    <span class="k-card-title">Coming from Gradle</span>
    <p>Concept and command mapping, and what deliberately does not translate.</p>
  </a>
</div>

If you have used [Cargo], you already know how Kargo feels:

```bash
kargo new my-app
cd my-app
kargo add org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0
kargo run
```

No wrapper script, no configuration phase, no build script language to learn.

[Cargo]: https://doc.rust-lang.org/cargo/

## Why Kargo

Kotlin's tooling is powerful but heavy. A new Kotlin project starts with a Gradle
wrapper, two or three build scripts in a DSL that is itself a Kotlin program, a
settings file, a version catalog, and a plugin block — before a single line of
application code. Changing a dependency means editing a program, and understanding
a build means reading one.

Kargo takes the opposite position: **a build is configuration, not a program.**

|  | Gradle | Kargo |
|---|---|---|
| Configuration | Kotlin/Groovy DSL scripts | Declarative TOML |
| Startup | JVM boot + script compilation | Native binary, no configuration phase |
| Dependencies | Maven repos via custom resolution | Maven repos via standard protocol |
| Toolchain | You install Kotlin and the JDK | Auto-downloaded and pinned per project |
| Multiplatform | First-class, plugin-configured | First-class, declared in the manifest |
| Compose | Plugin | Built in |
| Flavors | Android-only (`productFlavors`) | Every target |
| Lint and format | Third-party plugins | Built in |
| Extensibility | Full programmatic power | Subcommands, scripts, hooks |

What Kargo deliberately does *not* try to be is a general-purpose task runner.
Gradle lets you express anything because a build script is code. Kargo covers the
Kotlin build lifecycle declaratively and hands off the unusual cases to
[plugins and hooks](guide/plugins.md). If your build genuinely needs arbitrary
programmable task graphs, Gradle is the right tool and Kargo will not replace it.

## Who this is for

- **Kotlin/JVM** application and library authors who want a build file they can read.
- **Kotlin Multiplatform** teams tired of configuring source-set hierarchies by hand.
- **Compose Multiplatform** developers who want one target list, not one plugin per target.
- **Android-adjacent** projects that need build flavors without the whole Android Gradle Plugin.

## How these docs are organized

- **[Getting Started](getting-started/installation.md)** — install Kargo, create a project,
  understand the layout it generates.
- **[Using Kargo](guide/manifest.md)** — task-oriented guides. Start here for "how do I…"
  questions: add a dependency, build a variant, publish, wire up CI.
- **[Reference](reference/commands.md)** — the exhaustive detail. Every command, every
  manifest key, every environment variable.
- **[How Kargo Works](design/lifecycle.md)** — what happens between `kargo build` and a JAR.
  Useful when something surprises you; not required reading.
- **[Contributing](contributing/index.md)** — for people working on Kargo itself.

## A note on status

Kargo is pre-1.0 and under active development. These docs describe the tool Kargo is
being built to be — it is the specification the implementation works toward, not a
report on what compiled this morning. Features that do not fully exist yet are
marked, so you can tell the difference at a glance:

| Marker | Meaning |
|---|---|
| 🟢 **Implemented** | Works today. Behaves as documented, bugs aside. |
| 🟡 **Partial** | Partly working. The page says exactly which part. |
| ⚪ **Planned** | Specified and designed, not yet built. |

Every page opens with its status. The [Implementation Status](status.md) page
collects all of them in one table alongside the roadmap, and is the single source
of truth when a page and your terminal disagree.

## Getting help

- **Issues and discussion** — [github.com/dejanradmanovic/kargo](https://github.com/dejanradmanovic/kargo)
- **Something wrong here?** Every page has an edit link in the top-right corner.
- **Stuck?** [Troubleshooting](guide/troubleshooting.md) covers the common failures.

## License

Kargo is dual-licensed under [MIT](https://github.com/dejanradmanovic/kargo/blob/main/LICENSE-MIT)
or [Apache-2.0](https://github.com/dejanradmanovic/kargo/blob/main/LICENSE-APACHE), at your option.
