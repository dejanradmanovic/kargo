# npm distribution

`npm i -g @kargobuild/kargo` puts the native `kargo` binary on `PATH`. Six
packages make that work:

| Package | Contents |
|---|---|
| `@kargobuild/kargo` | `bin/kargo.js`, the launcher. No binary. |
| `@kargobuild/kargo-darwin-arm64` | `bin/kargo` |
| `@kargobuild/kargo-darwin-x64` | `bin/kargo` |
| `@kargobuild/kargo-linux-arm64` | `bin/kargo` |
| `@kargobuild/kargo-linux-x64` | `bin/kargo` |
| `@kargobuild/kargo-win32-x64` | `bin/kargo.exe` |

The five platform packages are `optionalDependencies` of the launcher and carry
`os`, `cpu` and — on Linux — `libc`, so npm installs exactly the one that
matches the host and skips the rest without failing.

## Why optional dependencies and not a postinstall script

A `postinstall` downloader needs one package instead of six, but it installs
nothing under `--ignore-scripts`, which CI images and locked-down registries
increasingly set by default. A shim that silently produces no binary there is
worse than no shim. Optional dependencies also put the download behind npm's own
tarball integrity, so no install-time verification code has to be right.

That integrity covers the registry-to-user hop only. The release-to-package hop
is ours, and the `publish-npm` job checks every archive against its
`sha256sums.txt` row **before** extracting any of them — otherwise npm would be
faithfully distributing whatever we happened to download.

The cost is five extra names under a scope we own, and that `kargo` now starts
through Node when installed this way — tens of milliseconds a native install
does not pay. `installation.md` says so, and points daily users at the binary.

## Why the launcher exists at all

npm links the `bin` entries of the package being installed, not those of its
dependencies. A platform package declaring `bin` would therefore expose nothing
after `npm i -g @kargobuild/kargo`. The launcher resolves
`@kargobuild/kargo-<platform>/bin/kargo` and execs it, forwarding `argv` and
inheriting stdio.

It does four things beyond exec, each for a reason:

- **Forwards `SIGINT`, `SIGTERM`, `SIGHUP` and `SIGBREAK` to the child.**
  `crates/kargo-cli/src/signals.rs` handles SIGTERM and nothing else,
  deliberately, because that is the signal a supervisor sends to Kargo alone.
  A launcher that died on it would orphan the binary and the program it is
  running. Keep the forwarded list in sync with that module.
- **Re-raises a terminating signal rather than exiting 1**, so Ctrl+C does not
  read as a build failure to whatever is watching the exit status, and the
  signal that stopped the build is not lost. Re-raising is only fatal while the
  disposition still is, so when it is not the launcher exits `128 + n` the way a
  shell reports it, rather than draining the loop and exiting 0. SIGKILL is the
  exception and cannot be anything else: it is not deliverable to a handler, so
  a supervisor that escalates to it against the launcher's PID alone leaves the
  binary running. A supervisor that must own the process directly wants the
  native install, not this one.
- **Checks the platform package's version against its own.** Node resolves by
  walking up `node_modules`, so a hoisted copy from an unrelated install can
  answer instead of the pinned optional dependency. Without the check that
  silently runs the wrong binary.

- **Sets `KARGO_INSTALLED_BY=npm` in the child's environment**, so
  `kargo self update` refuses rather than replacing a file the next
  `npm install` reverts. `crates/kargo-ops/src/install_channel.rs` recognises
  the `@kargobuild/kargo-<platform>` package from the path on its own; the
  variable covers the trees where that is not what the launcher resolved.

## Why every version here is 0.0.0

Because the tag is the only thing that knows the real number, and two sources of
truth for a version is one too many. release-plz bumps
`[workspace.package].version` and nothing else — it has no hook for a file
outside a Cargo manifest — so keeping these six in step by hand would mean a
number that silently goes stale after every release.

Instead `scripts/stamp-npm-version.mjs` writes the tag into all six manifests,
including the launcher's `optionalDependencies` pins, as a step in the
`publish-npm` job. The committed `0.0.0` is never published, and it cannot
drift because nothing reads it.

It also keeps a local `npm pack` honest: the launcher compares its own version
against the resolved platform package's, and with `0.0.0` on both sides that
check passes without pretending to be a release.

## bin/ is empty here

No binary is committed. The `publish-npm` job in `.github/workflows/release.yml`
downloads the **release assets** rather than the build artifacts — npm has to
ship the bytes a user downloading the release would get — verifies all five
against `sha256sums.txt`, and only then extracts each into its platform `bin/`.

## First publish is manual

A trusted publisher is configured per package on npmjs.com, and that needs the
package to already exist. So each of the six is published by hand once:

A published version can never be reused, so every step below has to stop the
ones after it. The subshell is what makes `set -eu` do that without leaving it
set in the shell you pasted into.

```bash
(
  set -eu

  # The release decides the version: the binaries and the number must come from
  # the same tag, or the package says one thing and contains another.
  tag=v0.7.0

  gh release download "$tag" --dir release --repo kargobuild/kargo
  ( cd release && sha256sum --check sha256sums.txt )

  # Stage each binary exactly as the "Stage each binary" step in release.yml
  # does, then take the version from the same tag:
  node scripts/stamp-npm-version.mjs "${tag#v}"

  platforms="darwin-arm64 darwin-x64 linux-arm64 linux-x64 win32-x64"

  # Named rather than counted, so a missing binary is reported instead of
  # passing on a stray file elsewhere. Publishing any of these without all five
  # staged burns versions that cannot be reissued.
  for slug in $platforms; do
    case $slug in
      win32-x64) exe=kargo.exe ;;
      *) exe=kargo ;;
    esac
    test -s "packaging/npm/platforms/$slug/bin/$exe" || {
      echo "not staged: packaging/npm/platforms/$slug/bin/$exe" >&2
      exit 1
    }
  done

  # All five, then the launcher: it pins them by exact version, so a launcher
  # published without them is broken on every platform it cannot resolve.
  for slug in $platforms; do
    npm publish --access public "packaging/npm/platforms/$slug"
  done
  npm publish --access public packaging/npm/kargo
)
```

Add `--tag next` for a prerelease version, so it does not take over `latest`.

Then add a trusted publisher to each of the six (repository `kargobuild/kargo`,
workflow `release.yml`) and set the **`NPM_PUBLISH` repository variable to
`true`**. Until that variable is set the job skips with a warning rather than
failing every release, the same way `release-plz.yml` handles a missing token.

After that there is no `NPM_TOKEN`: the job authenticates over OIDC with
`id-token: write`, and npm attaches provenance on its own.

## Trying it locally

```bash
# From a release archive, for the host platform:
mkdir -p packaging/npm/platforms/linux-x64/bin
tar xzf kargo-x86_64-unknown-linux-gnu.tar.gz \
  -C packaging/npm/platforms/linux-x64/bin kargo

cd packaging/npm/kargo
npm pack --dry-run          # check `files` resolves
node bin/kargo.js --version # exercises the launcher's resolution path
```

`node bin/kargo.js --version` only works once the matching platform package is
resolvable, so link it first (`npm link ../platforms/linux-x64`) or run the pack
from an install tree.
