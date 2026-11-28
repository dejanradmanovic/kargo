<p align="center">
  <img src="docs/src/assets/kargo-logo.svg" alt="Kargo" width="248" height="64">
</p>

<p align="center">
  A fast, modern build and dependency management tool for Kotlin, written in Rust.
</p>

<p align="center">
  <a href="https://dejanradmanovic.github.io/kargo/"><strong>Documentation</strong></a> ·
  <a href="https://dejanradmanovic.github.io/kargo/getting-started/installation.html">Getting Started</a> ·
  <a href="https://dejanradmanovic.github.io/kargo/reference/commands.html">Commands</a> ·
  <a href="https://dejanradmanovic.github.io/kargo/status.html">Status</a>
</p>

<p align="center">
  <a href="https://github.com/dejanradmanovic/kargo/actions/workflows/ci.yml"><img src="https://github.com/dejanradmanovic/kargo/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://codecov.io/gh/dejanradmanovic/kargo"><img src="https://codecov.io/gh/dejanradmanovic/kargo/branch/main/graph/badge.svg" alt="Coverage"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

---

Inspired by [Cargo](https://doc.rust-lang.org/cargo/), Kargo replaces Gradle's complexity with a single declarative `Kargo.toml` manifest while staying fully compatible with the Maven ecosystem.

> **Status:** Pre-1.0 and under active development. Project scaffolding, toolchain management, Maven resolution, and JVM compilation work today; multiplatform builds, flavors, linting, and publishing are in progress. The [Implementation Status](https://dejanradmanovic.github.io/kargo/status.html) page tracks every feature.

---

## Why Kargo?

| | Gradle | Kargo |
|---|--------|-------|
| **Config** | Kotlin/Groovy DSL scripts | Declarative TOML |
| **Startup** | JVM boot + script compilation | Native binary, no configuration phase |
| **Toolchain** | You install Kotlin and the JDK | Auto-downloaded and pinned per project |
| **Deps** | Maven repos via custom resolution | Maven repos via standard protocol |
| **KMP** | First-class, plugin-configured | First-class, declared in the manifest |
| **Compose** | Plugin | Built in |
| **Flavors** | Android-only | Every target |
| **Lint & format** | Third-party plugins | Built in |

---

## Quick Start

```bash
# Install (requires Rust 1.91+)
git clone https://github.com/dejanradmanovic/kargo.git
cd kargo
cargo install --path crates/kargo-cli

# Create and run a project
kargo new my-app
cd my-app
kargo add org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0
kargo run
```

That's the whole setup — Kargo downloads the Kotlin compiler itself.

### Kargo.toml

```toml
[package]
name = "my-app"
group = "com.example"
version = "0.1.0"
kotlin = "2.4.21"
main-class = "com.example.MainKt"

[targets.jvm]
java-target = "25"

[dependencies]
kotlinx-coroutines-core = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"

[dev-dependencies]
kotlin-test = "org.jetbrains.kotlin:kotlin-test:2.4.21"
```

### Templates

```bash
kargo new my-app                       # JVM application (default)
kargo new my-lib --template lib        # JVM library
kargo new my-kmp --template kmp        # Kotlin Multiplatform (JVM + iOS)
kargo new my-cmp --template cmp        # Compose Multiplatform
kargo new my-droid --template android  # Android
```

### Common commands

```bash
kargo build --release        # build
kargo test --filter MyTest   # test
kargo check                  # type-check only
kargo tree --why some-dep    # why is this dependency here?
kargo audit                  # scan for known vulnerabilities
kargo toolchain list         # manage Kotlin versions
```

Full details in the **[Command Reference](https://dejanradmanovic.github.io/kargo/reference/commands.html)**.

---

## Documentation

The [Kargo documentation](https://dejanradmanovic.github.io/kargo/) covers everything:

- **[Getting Started](https://dejanradmanovic.github.io/kargo/getting-started/installation.html)** — install, scaffold, understand the layout
- **[Using Kargo](https://dejanradmanovic.github.io/kargo/guide/manifest.html)** — task-oriented guides: dependencies, building, testing, multiplatform, flavors, CI
- **[Reference](https://dejanradmanovic.github.io/kargo/reference/commands.html)** — every command, manifest key, and environment variable
- **[How Kargo Works](https://dejanradmanovic.github.io/kargo/design/lifecycle.html)** — the build lifecycle, resolution, caching
- **[Coming from Gradle](https://dejanradmanovic.github.io/kargo/guide/from-gradle.html)** — concept and command mapping

Sources live in [`docs/src/`](docs/src/) as plain Markdown. Build locally with:

```bash
cargo install mdbook
mdbook serve docs --open
```

---

## Architecture

Kargo is a Rust workspace of 10 crates:

| Crate | Responsibility |
|---|---|
| `kargo-cli` | Binary entry point, clap parsing |
| `kargo-ops` | High-level operations, one per command |
| `kargo-core` | Data types, manifest and lockfile parsing |
| `kargo-resolver` | Dependency resolution (Maven nearest-wins) |
| `kargo-maven` | Maven protocol: POM, metadata, download, publish |
| `kargo-compiler` | Kotlin compiler orchestration, incremental builds, cache |
| `kargo-toolchain` | Kotlin/JDK/SDK download and discovery |
| `kargo-plugin` | Plugin system and hook dispatch |
| `kargo-lint` | Lint engine and formatter |
| `kargo-util` | Shared utilities |

```mermaid
graph LR
    CLI[kargo-cli] --> OPS[kargo-ops]
    OPS --> CORE[kargo-core]
    OPS --> RESOLVER[kargo-resolver]
    OPS --> COMPILER[kargo-compiler]
    OPS --> LINT[kargo-lint]
    OPS --> PLUGIN[kargo-plugin]
    OPS --> TOOLCHAIN[kargo-toolchain]
    COMPILER --> TOOLCHAIN
    RESOLVER --> MAVEN[kargo-maven]
    COMPILER --> CORE
    MAVEN --> CORE
    CORE --> UTIL[kargo-util]
```

Details and the dependency rules: [Crate Architecture](https://dejanradmanovic.github.io/kargo/contributing/architecture.html).

---

## Contributing

```bash
cargo build                                              # build all crates
cargo test --workspace                                   # run all tests
cargo fmt --all -- --check                               # format gate
cargo clippy --workspace --all-targets -- -D warnings    # lint gate
git config core.hooksPath .githooks                      # run the gates pre-push
```

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [contributor
guide](https://dejanradmanovic.github.io/kargo/contributing/index.html). The
[Implementation Status](https://dejanradmanovic.github.io/kargo/status.html) page
lists what still needs building.

### Prerequisites

- Rust 1.91+ (the floor is `[workspace.package].rust-version`)
- A JDK, for tests that compile Kotlin

---

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
