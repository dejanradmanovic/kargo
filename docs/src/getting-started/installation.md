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
base=https://github.com/kargobuild/kargo/releases/latest/download
asset=kargo-x86_64-unknown-linux-gnu.tar.gz

curl -fsSLO "$base/$asset"
curl -fsSLO "$base/sha256sums.txt"
sha256sum --ignore-missing --check sha256sums.txt   # must print: OK

tar xzf "$asset"
install -Dm755 kargo ~/.local/bin/kargo
```

**macOS** (swap `aarch64` for `x86_64` on Intel):

```bash
base=https://github.com/kargobuild/kargo/releases/latest/download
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
$base  = "https://github.com/kargobuild/kargo/releases/latest/download"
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

## Install with a package manager

```bash
brew install kargobuild/tap/kargo      # macOS and Linux
```

```powershell
scoop bucket add kargobuild https://github.com/kargobuild/scoop-bucket
scoop install kargo

winget install KargoBuild.Kargo        # or this
choco install kargo                    # or this
```

```bash
sudo snap install kargo --classic      # Ubuntu and other snap distros
paru -S kargo-bin                      # Arch, or any AUR helper
```

`--classic` is required and not a shortcut: Kargo keeps its toolchains in
`~/.kargo`, which a confined snap cannot reach because the `home` interface does
not cover hidden directories, and it executes compilers it downloaded itself.
The `go`, `node`, `rustup` and `flutter` snaps are classic for the same reasons.

Every one of them carries the SHA-256 of the archive it fetches, taken from the
release's own `sha256sums.txt`, so the download is verified without you doing it
by hand. Afterwards `brew upgrade kargo`, `scoop update kargo`,
`winget upgrade KargoBuild.Kargo`, `choco upgrade kargo`,
`sudo snap refresh kargo` and your AUR helper's upgrade all work as normal.

| Channel | Published by | Lag behind a release |
|---|---|---|
| Homebrew tap | us, automatically | minutes |
| Scoop bucket | us, automatically | minutes |
| AUR `kargo-bin` | us, automatically | minutes |
| Snap | us, automatically | minutes |
| Chocolatey | us, but through moderation | hours to days |
| winget | us, but through review | hours to days |

All six are ours — none is a third party repackaging Kargo. winget is the only
two with a queue in front of them: winget manifests go through a pull request
into `microsoft/winget-pkgs`, and a Chocolatey push sits pending until a
moderator approves it, so both can lag a release. The other four do not.

Two names are qualified rather than plain, both because `kargo` was taken by
[Akuity's GitOps promoter](https://kargo.io/):

- `brew install kargo` installs theirs, so ours is reached through the tap.
- The AUR package is `kargo-bin`, since their CLI holds `kargo-cli-bin` there.
  It `provides` and `conflicts` with `kargo`, so a source package can replace it
  cleanly later.

Prereleases reach one channel only. Snap has real channels, so an `-rc` tag goes
to `beta` — `sudo snap install kargo --classic --beta`. A tap holds one formula and a
bucket one manifest, with nowhere to put a candidate beside the stable release,
so an `-rc` leaves Homebrew, Scoop, winget, Chocolatey and the AUR on the last stable
version. Otherwise the [release
page](https://github.com/kargobuild/kargo/releases) is how you get one.


## Install with npm

For a project that already has Node in its toolchain, or a CI image that has npm
and little else:

```bash
npm i -g @kargobuild/kargo
kargo --version
```

Or without installing anything globally:

```bash
npx @kargobuild/kargo new hello
```

`@kargobuild/kargo` carries no binary of its own. It declares one
`optionalDependencies` entry per platform, each tagged with `os` and `cpu`, so
npm installs the one that matches the host and skips the other four:

| Host | Package |
|---|---|
| Linux, x86-64 | `@kargobuild/kargo-linux-x64` |
| Linux, ARM64 | `@kargobuild/kargo-linux-arm64` |
| macOS, Apple silicon | `@kargobuild/kargo-darwin-arm64` |
| macOS, Intel | `@kargobuild/kargo-darwin-x64` |
| Windows, x86-64 | `@kargobuild/kargo-win32-x64` |

Any client that honours `os` and `cpu` resolves it the same way, pnpm and Yarn
included.

Two things to know before choosing this path over the archive above:

- **`kargo` starts through Node.** What lands on your `PATH` is a launcher that
  execs the native binary, costing tens of milliseconds per invocation that the
  prebuilt archive does not. For a command you run all day, prefer the binary.
- **`--omit=optional` and `--no-optional` break it.** Either flag skips the
  platform package, and `kargo` then exits reporting exactly that. Install
  without them.

musl systems, Alpine included, are not covered: the Linux packages declare
`"libc": ["glibc"]`, so npm skips them there and the launcher has nothing to
run. Use [Install from source](#install-from-source).

To pin a version rather than take the newest, `npm i -g @kargobuild/kargo@0.7.0`.

## Install from source

For a platform with no published binary, or to run an unreleased `main`. This path
needs **Rust 1.91 or newer** ([rustup](https://rustup.rs)) and **Git**. The Rust
floor tracks `[workspace.package].rust-version` in the repository, so if `cargo
install` reports an unsupported edition or a missing feature, run `rustup update
stable` first.

```bash
git clone https://github.com/kargobuild/kargo.git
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
cargo install --git https://github.com/kargobuild/kargo \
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

`self update` also regenerates the completion scripts it installed, so they
describe the binary you now have. Re-running the download or rebuilding from
source does not — run `kargo completions <shell> --install` again after either.

Or re-run the download above: `latest/download` always resolves to the newest
release. From a source checkout:

```bash
git pull && cargo install --path crates/kargo-cli --force
```

Installed through a package manager? Use its own upgrade — `brew upgrade kargo`,
`scoop update kargo`, `winget upgrade KargoBuild.Kargo`, `choco upgrade kargo`,
`sudo snap refresh kargo`, `npm i -g @kargobuild/kargo@latest`, or your AUR
helper. `self update` would replace a file the package manager believes it owns:
its metadata would go on reporting the version it installed, and with npm the
next `npm install` reverts the binary.

So `self update` refuses there, naming that channel's own upgrade command, and
exits 2. It recognises each channel's install directory from the path it is
running from — npm's platform package included, and a Scoop or Chocolatey root
you have moved with `SCOOP`, `SCOOP_GLOBAL` or `ChocolateyInstall` — and the npm
launcher also sets
[`KARGO_INSTALLED_BY`](../reference/environment-variables.md#variables-kargo-reads)
for the trees where that package is not what it resolved. `--check` is never
refused, since it installs nothing, and `kargo self update --force` replaces the
binary anyway for when that is what you want.

The AUR package is the one channel this cannot see: it installs to `/usr/bin`,
where a binary you placed yourself is indistinguishable from one pacman placed,
so `self update` proceeds and leaves the package database describing a version
that is no longer there.

## Uninstalling

Remove the binary, then the one directory Kargo writes to:

```bash
rm -f ~/.local/bin/kargo       # or /usr/local/bin/kargo
rm -rf ~/.kargo
```

Installed from source instead? `cargo uninstall kargo-cli` removes the binary.
Through a package manager, use its own: `brew uninstall kargo`,
`scoop uninstall kargo`, `winget uninstall KargoBuild.Kargo`,
`choco uninstall kargo`,
`sudo snap remove kargo`, or `pacman -R kargo-bin`.
Through npm, `npm rm -g @kargobuild/kargo` removes it and the platform package
with it. Either way, `~/.kargo` is left behind and is yours to delete.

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

`--install` writes the script where your shell reads it and prints anything
left to do. `bash`, `zsh`, `fish`, `powershell` and `elvish` are accepted:

```bash
kargo completions bash --install
```

That is the whole setup for **bash** and **fish**: both load the directory the
script lands in. Start a new shell and press Tab.

**zsh** installs to `~/.zfunc/_kargo`, which zsh reads only if the directory is
on `$fpath`. Add this to `~/.zshrc` *above* its `compinit` line — `compinit`
builds the completion table, so a line below it comes too late:

```bash
fpath=(~/.zfunc $fpath)
```

**powershell** and **elvish** have no completions directory, so their scripts
go under `~/.kargo/completions/` and the install output prints the one line to
add — a dot-source line for `$PROFILE`, an `eval` line for
`~/.config/elvish/rc.elv`. For PowerShell, `$PROFILE` may not exist yet;
`New-Item -Type File -Force $PROFILE` creates it.

Installing again replaces the script, and [`kargo self update`](#updating) does
that for every shell you installed this way, so an upgrade never leaves you
completing commands the binary no longer has.

Without `--install` the script goes to stdout, which is what you want for a
system-wide install or a path of your own:

```bash
kargo completions bash | sudo tee /etc/bash_completion.d/kargo > /dev/null
kargo completions powershell | Out-String | Invoke-Expression   # this session only
```

Scripts installed by hand are not refreshed on upgrade; regenerate them
yourself. Completions cover kargo's own commands and flags — subcommands
provided by plugins are not completed yet.

## Next steps

Create something: [Your First Project](first-project.md).
