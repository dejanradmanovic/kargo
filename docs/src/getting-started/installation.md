# Installation

> **Status:** 🟢 Implemented. See [Implementation Status](../status.md).

Kargo is a single native binary. It brings its own Kotlin compiler, so Kotlin is the
one thing you do *not* need to install first.

## Prerequisites

| Requirement | Why |
|---|---|
| **A JDK (17 or newer)** | Needed to *run* the Kotlin compiler and JVM builds. Kargo discovers one, or installs it on request. |

That is the whole list. Everything else — the Kotlin compiler, and the Compose
compiler plugin when you enable it — Kargo downloads on demand. Rust is needed only
if you choose to [build from source](#install-from-source).

## Download a prebuilt binary

Five platforms are published with every release, each as a single-file archive:

| Platform | Asset |
|---|---|
| Linux, x86-64 | `kargo-x86_64-unknown-linux-gnu.tar.gz` |
| Linux, ARM64 | `kargo-aarch64-unknown-linux-gnu.tar.gz` |
| macOS, Apple silicon | `kargo-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `kargo-x86_64-apple-darwin.tar.gz` |
| Windows, x86-64 | `kargo-x86_64-pc-windows-msvc.zip` |

Every release also publishes `sha256sums.txt`, covering all five. The commands below
verify against it before installing — one extra line, for a binary you are about to
put on your `PATH`.

**Linux** (swap `x86_64` for `aarch64` on ARM):

```bash
base=https://github.com/dejanradmanovic/kargo/releases/latest/download
asset=kargo-x86_64-unknown-linux-gnu.tar.gz

curl -fsSLO "$base/$asset"
curl -fsSLO "$base/sha256sums.txt"
sha256sum --ignore-missing --check sha256sums.txt   # must print: OK

tar xzf "$asset"
install -Dm755 kargo ~/.local/bin/kargo
```

**macOS** (swap `aarch64` for `x86_64` on Intel):

```bash
base=https://github.com/dejanradmanovic/kargo/releases/latest/download
asset=kargo-aarch64-apple-darwin.tar.gz

curl -fsSLO "$base/$asset"
curl -fsSLO "$base/sha256sums.txt"
shasum -a 256 --ignore-missing --check sha256sums.txt   # must print: OK

tar xzf "$asset"
sudo install -m 755 kargo /usr/local/bin/kargo
```

The binaries are not notarized, so the first run may be blocked by Gatekeeper. Clear
it with `xattr -d com.apple.quarantine /usr/local/bin/kargo`.

**Windows** (PowerShell):

```powershell
$base  = "https://github.com/dejanradmanovic/kargo/releases/latest/download"
$asset = "kargo-x86_64-pc-windows-msvc.zip"

Invoke-WebRequest "$base/$asset" -OutFile $asset
Invoke-WebRequest "$base/sha256sums.txt" -OutFile sha256sums.txt

# Compare the archive's hash with its row in sha256sums.txt.
$want = (Select-String -Path sha256sums.txt -SimpleMatch $asset).Line.Split()[0]
$got  = (Get-FileHash $asset -Algorithm SHA256).Hash.ToLower()
if ($want -ne $got) { throw "checksum mismatch for $asset" }

Expand-Archive $asset -DestinationPath "$env:LOCALAPPDATA\Kargo" -Force
```

Then add `%LOCALAPPDATA%\Kargo` to your `PATH`.

To pin a version rather than take the newest, replace `latest/download` with
`download/v0.2.0`.

Confirm it works:

```bash
kargo --version
```

## Install from source

For a platform with no published binary, or to run an unreleased `main`. This path
needs **Rust 1.91 or newer** ([rustup](https://rustup.rs)) and **Git**. The Rust
floor tracks `[workspace.package].rust-version` in the repository, so if `cargo
install` reports an unsupported edition or a missing feature, run `rustup update
stable` first.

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

## Install a specific revision from source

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

Or re-run the download above: `latest/download` always resolves to the newest
release. From a source checkout:

```bash
git pull && cargo install --path crates/kargo-cli --force
```

## Uninstalling

Remove the binary, then the one directory Kargo writes to:

```bash
rm -f ~/.local/bin/kargo       # or /usr/local/bin/kargo
rm -rf ~/.kargo
```

Installed from source instead? `cargo uninstall kargo-cli` removes the binary.

## Platform notes

**Linux** — No extra setup. For Android targets, set `ANDROID_HOME` or add
`ANDROID_SDK=/path/to/sdk` to your project's [`.kargo.env`](../guide/secrets.md).

**macOS** — Install the Xcode command line tools (`xcode-select --install`) before
building Apple targets. Kargo locates SDKs through `xcrun`.

**Windows** — Builds and runs natively; no WSL required. Paths in `Kargo.toml` use
forward slashes and are normalized for you. Native Kotlin targets are not supported
on Windows hosts.

## Shell completions

> **Status:** 🟢 Implemented.

`kargo completions <shell>` writes a completion script to stdout. The script is
generated from the installed binary's own command surface, so regenerate it
after upgrading kargo. `bash`, `zsh`, `fish`, `powershell` and `elvish` are
accepted.

**bash** — system-wide, or `~/.local/share/bash-completion/completions/kargo`
for one user:

```bash
kargo completions bash | sudo tee /etc/bash_completion.d/kargo > /dev/null
```

**zsh** — the file goes in a directory on `$fpath`, and the name must be
`_kargo`:

```bash
mkdir -p ~/.zfunc
kargo completions zsh > ~/.zfunc/_kargo
```

Then make sure `~/.zshrc` has `fpath=(~/.zfunc $fpath)` *before* its
`compinit` line, and start a new shell.

**fish** — loaded automatically from the completions directory:

```bash
kargo completions fish > ~/.config/fish/completions/kargo.fish
```

**powershell** — append to your profile so it loads in every session:

```powershell
kargo completions powershell | Out-String | Invoke-Expression   # this session
kargo completions powershell | Add-Content -Path $PROFILE       # every session
```

`$PROFILE` may not exist yet; `New-Item -Type File -Force $PROFILE` creates it.

**elvish** — append to `~/.config/elvish/rc.elv`:

```bash
kargo completions elvish >> ~/.config/elvish/rc.elv
```

Completions cover kargo's own commands and flags. Subcommands provided by
plugins are not completed yet.

## Next steps

Create something: [Your First Project](first-project.md).
