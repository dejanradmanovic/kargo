# Kargo

A fast, modern build and dependency management tool for Kotlin, written in Rust.

Inspired by [Cargo](https://doc.rust-lang.org/cargo/), Kargo replaces Gradle's
complexity with a single declarative `Kargo.toml` manifest while staying fully
compatible with the Maven ecosystem.

**[Documentation](https://kargo.build/)** ·
[Getting Started](https://kargo.build/getting-started/installation.html) ·
[Commands](https://kargo.build/reference/commands.html) ·
[Status](https://kargo.build/status.html) ·
[GitHub](https://github.com/kargobuild/kargo)

> **Status:** Pre-1.0 and under active development. Project scaffolding,
> toolchain management, Maven resolution, and JVM compilation work today;
> multiplatform builds, flavors, linting, and publishing are in progress. The
> [Implementation Status](https://kargo.build/status.html) page tracks every
> feature.

## Install

```sh
npm i -g @kargobuild/kargo
kargo --version
```

Or without installing:

```sh
npx @kargobuild/kargo new hello
```

This package contains no binary of its own. It declares one
`optionalDependencies` entry per platform, each tagged with `os` and `cpu`, so
npm installs the one matching your machine and skips the rest:

| Host | Package |
|---|---|
| Linux, x86-64 | `@kargobuild/kargo-linux-x64` |
| Linux, ARM64 | `@kargobuild/kargo-linux-arm64` |
| macOS, Apple silicon | `@kargobuild/kargo-darwin-arm64` |
| macOS, Intel | `@kargobuild/kargo-darwin-x64` |
| Windows, x86-64 | `@kargobuild/kargo-win32-x64` |

Two things to know about this channel specifically:

- **`kargo` starts through Node here.** What lands on your `PATH` is a small
  launcher that execs the native binary, costing tens of milliseconds per
  invocation that a direct install does not. For a command you run all day,
  prefer the [prebuilt
  archive](https://kargo.build/getting-started/installation.html).
- **`--omit=optional` breaks it**, since it skips the platform package. musl
  systems, Alpine included, are not covered either: the Linux packages declare
  `"libc": ["glibc"]`.

Update with `npm i -g @kargobuild/kargo@latest`. `kargo self update` refuses
here and says so: it would replace the binary inside the platform package, which
the next `npm install` overwrites, leaving npm reporting a version it did not
install.

## Why Kargo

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

## Kargo.toml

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

## Templates

```sh
kargo new my-app                       # JVM application (default)
kargo new my-lib --template lib        # JVM library
kargo new my-kmp --template kmp        # Kotlin Multiplatform (JVM + iOS)
kargo new my-cmp --template cmp        # Compose Multiplatform
kargo new my-droid --template android  # Android
```

## Common commands

```sh
kargo build --release        # build
kargo test --filter MyTest   # test
kargo check                  # type-check only
kargo tree --why some-dep    # why is this dependency here?
kargo audit                  # scan for known vulnerabilities
kargo toolchain list         # manage Kotlin versions
```

Full details in the [Command
Reference](https://kargo.build/reference/commands.html).

## Contributing

Issues and pull requests are welcome at
[kargobuild/kargo](https://github.com/kargobuild/kargo). The
[contributor guide](https://kargo.build/contributing/index.html) covers the
layout, the conventions and how the tests are organised.

## License

Dual-licensed under
[MIT](https://github.com/kargobuild/kargo/blob/main/LICENSE-MIT) or
[Apache-2.0](https://github.com/kargobuild/kargo/blob/main/LICENSE-APACHE), at
your option.
