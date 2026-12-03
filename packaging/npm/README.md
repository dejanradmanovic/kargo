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
worse than no shim. Optional dependencies also get npm's own tarball integrity
for free, rather than a checksum we verify ourselves.

The cost is five extra names under a scope we own, and that `kargo` now starts
through Node when installed this way — tens of milliseconds a native install
does not pay. `installation.md` says so, and points daily users at the binary.

## Why the launcher exists at all

npm links the `bin` entries of the package being installed, not those of its
dependencies. A platform package declaring `bin` would therefore expose nothing
after `npm i -g @kargobuild/kargo`. The launcher resolves
`@kargobuild/kargo-<platform>/bin/kargo` and execs it, forwarding `argv`,
inheriting stdio, and re-raising a terminating signal so Ctrl+C does not read
as a build failure to whatever is watching the exit status.

## bin/ is empty here

No binary is committed. Each platform `bin/` directory is created at release
time from the archive the GitHub release already publishes, and the version in
all six `package.json` files is rewritten to the tag. #309 owns that step.

`version` is kept equal to `[workspace.package].version` in the root
`Cargo.toml` so a release is one number everywhere. Nothing enforces that yet —
if these six drift from the workspace, that is the bug.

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
