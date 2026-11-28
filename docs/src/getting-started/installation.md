# Installation

> **Status:** 🟢 Implemented — install from source. Prebuilt binaries are ⚪ planned; see [Implementation Status](../status.md).

Kargo is a single native binary. It brings its own Kotlin compiler, so Kotlin is the
one thing you do *not* need to install first.

## Prerequisites

| Requirement | Why |
|---|---|
| **Rust 1.91 or newer** | Only to build Kargo itself. Install via [rustup](https://rustup.rs). |
| **A JDK (17 or newer)** | Needed to *run* the Kotlin compiler and JVM builds. Kargo discovers one, or installs it on request. |
| **Git** | To clone the repository. |

Everything else — the Kotlin compiler, and the Compose compiler plugin when you
enable it — Kargo downloads on demand.

The Rust floor tracks `[workspace.package].rust-version` in the repository. If
`cargo install` complains about an unsupported edition or a missing feature, update
your toolchain with `rustup update stable`.

## Install from source

```bash
git clone https://github.com/dejanradmanovic/kargo.git
cd kargo
cargo install --path crates/kargo-cli
```

This builds in release mode and drops the `kargo` binary in `~/.cargo/bin`.

Make sure that directory is on your `PATH`:

```bash
# bash / zsh
export PATH="$HOME/.cargo/bin:$PATH"
```

```powershell
# PowerShell
$env:PATH = "$HOME\.cargo\bin;$env:PATH"
```

Then confirm it works:

```bash
kargo --version
```

## Install a specific revision

To pin a commit or tag rather than tracking `main`:

```bash
cargo install --git https://github.com/dejanradmanovic/kargo \
  --tag v0.2.0 \
  kargo-cli
```

## What Kargo writes to disk

Kargo keeps everything it downloads under one directory, so uninstalling is a
single `rm -rf`.

| Path | Contents |
|---|---|
| `~/.kargo/toolchains/` | Downloaded Kotlin compilers, one directory per version |
| `~/.kargo/cache/` | Maven artifact cache, mirroring the Maven repository layout |
| `~/.kargo/build-cache/` | Content-addressed compiled outputs |
| `~/.kargo/config.toml` | Your [global configuration](../reference/config.md) |

On Windows these live under `%USERPROFILE%\.kargo\`.

Nothing is written outside that directory and your project's `build/` folder.

## Updating

```bash
kargo self update
```

Or rebuild from a fresh checkout:

```bash
git pull && cargo install --path crates/kargo-cli --force
```

## Uninstalling

```bash
cargo uninstall kargo-cli
rm -rf ~/.kargo
```

## Platform notes

**Linux** — No extra setup. For Android targets, set `ANDROID_HOME` or add
`ANDROID_SDK=/path/to/sdk` to your project's [`.kargo.env`](../guide/secrets.md).

**macOS** — Install the Xcode command line tools (`xcode-select --install`) before
building Apple targets. Kargo locates SDKs through `xcrun`.

**Windows** — Builds and runs natively; no WSL required. Paths in `Kargo.toml` use
forward slashes and are normalized for you. Native Kotlin targets are not supported
on Windows hosts.

## Shell completions

> **Status:** ⚪ Planned.

```bash
kargo completions bash > /etc/bash_completion.d/kargo
kargo completions zsh  > ~/.zfunc/_kargo
kargo completions fish > ~/.config/fish/completions/kargo.fish
kargo completions powershell | Out-String | Invoke-Expression
```

## Next steps

Create something: [Your First Project](first-project.md).
