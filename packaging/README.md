# Packaging

Distribution metadata for the channels that are not the GitHub release itself.
`release.yml` owns all of it; nothing here is edited by hand per release.

| Directory | Channel | Shape | Destination |
|---|---|---|---|
| `npm/` | npmjs.com | Six real packages. Binaries are **restaged** into them. | registry publish |
| `homebrew/` | `kargobuild/homebrew-tap` | A template. URL + checksum. | git push, ours |
| `scoop/` | `kargobuild/scoop-bucket` | A template. URL + checksum. | git push, ours |
| `snap/` | Snap Store `kargo` | A template. Fetches + verifies the archive at build time. | store upload |
| `chocolatey/` | Chocolatey `kargo` | Two templates. URL + checksum. | **feed push, moderated** |
| `aur/` | AUR `kargo-bin` | Two templates. URL + checksum. | git push over SSH |
| `winget/` | `microsoft/winget-pkgs` | Three templates, keyed by version. | **pull request** |

That difference is the reason npm is the only channel that re-verifies the
archives: it republishes the bytes under our own name, so it has to check them
against `sha256sums.txt` before extracting. Homebrew and Scoop only *point* at
the release, and the checksum they carry is what verifies the download on the
user's machine.

## Homebrew and Scoop

`scripts/render-packaging.mjs <version> <sums> <out>` turns the two templates
into a formula and a manifest. Every platform fact lives in the templates —
the script only substitutes `{{version}}` and `{{sha256:<asset>}}`, looking each
asset up in the release's own `sha256sums.txt` — so adding a target means
editing a template and nothing else. It refuses to write anything if an asset is
missing from the sums or a placeholder survives, rather than emitting a formula
that would fail on a user's machine.

The `publish-brew-scoop` job renders, then pushes into each satellite
repository, committing only when the content changed. A re-run after a
half-finished release is therefore a no-op on whichever side already landed.

Two things it will not do:

- **Publish a prerelease.** A tap holds one formula and a bucket one manifest,
  so there is no equivalent of npm's `next` dist-tag to put an rc beside the
  stable release. A `-rc` tag skips the job with a notice and both satellites
  stay on the last stable version.
- **Go backwards.** Re-running an old release from the Actions UI is one click,
  and a plain push would fast-forward the satellites onto that older version,
  downgrading everyone's next `brew upgrade`. The job reads the version each
  satellite currently points at — both formats embed it in the download URL, so
  one grep covers Ruby and JSON alike — and refuses to replace it with an older
  one. The same version still copies, which is what makes a retry work.

## Snap

`confinement: classic`, for the same reasons the `go`, `node`, `rustup` and
`flutter` snaps are — all four are classic, which was the evidence for choosing
it rather than a guess:

- Kargo keeps toolchains and the build cache in `~/.kargo`, and the `home`
  interface does not reach hidden directories in `$HOME`.
- It executes compilers it downloaded itself, which a confined snap cannot do.
- It builds whatever directory it is pointed at, anywhere on disk.

Users therefore need `snap install kargo --classic`. That is not a wart to
remove; it is what the tool requires.

The snap does not build from source. `override-build` downloads the release
archive for the architecture being built, checks it against the checksum
rendered into the file, and installs the binary — so the snap ships the same
bytes as every other channel.

`build-attributes: [enable-patchelf]` points the binary's interpreter and rpath
at core24 inside the snap. Without it a classic snap resolves glibc from the
host and fails wherever that is older than the builder's -- which is what
basing on core24 is supposed to prevent. The classic linter checks the result,
so a binary that is not properly patched fails the build rather than a user's
machine.

One snap per architecture, each built on a runner of that architecture, so there
is nothing to cross-compile. `fail-fast: false`, because one architecture
failing should not withhold the other.

Snap is the only OS channel with real channels, so unlike the tap and the bucket
it has somewhere to put a prerelease: an `-rc` tag releases to `beta` rather
than `stable`.

It is the only channel that needs serializing. Its version check reads the
channel and then the build takes minutes, so two overlapping runs would both
pass the check against the same state and the later could move the channel
backwards. `concurrency` keyed on architecture and channel makes the second
re-read what the first published, with `cancel-in-progress: false` because
interrupting an upload is worse than waiting for one.

The downgrade guards treat an unreadable upstream differently depending on how
the run started. A tag push is always the newest version, so a transient
outage must not block it. A dispatch is the only way to ask for an *older*
version, so there the check has to succeed before anything is published --
otherwise an outage disables the guard exactly when it matters. npm carries
the same shape: a version that was never published is not a no-op on a
dispatch, because publishing it would take the `latest` dist-tag with it.

### One-time setup

- **Register the name**: `snapcraft register kargo`. Snapcraft is the only
  registry here where a name can be held without publishing.
- **`STORE_LOGIN`**, from `snapcraft export-login`, as an organization or
  repository secret. Without it `publish-snap` skips with a warning.

  It goes in the `SNAPCRAFT_STORE_CREDENTIALS` environment variable. The
  action's `store_login` input is not usable: it runs `snapcraft login --with`,
  which current snapcraft refuses -- *"'--with' is no longer supported"* -- and
  exits 64 before uploading anything. That is how v0.8.0's two snap jobs failed.

  If an upload now fails to authenticate, rather than failing on `--with`, then
  the credential itself is the pre-7 format from the abandoned
  `snapcore/snapcraft` container and has to be re-exported with snapcraft 7+ on
  a Linux machine: `snapcraft export-login --snaps kargo --channels stable,beta -`.
- **Upload before requesting classic confinement**, not after. The review team
  reviews a revision, so there has to be one: upload, then ask on the forum
  under *store-requests*, justifying the three points above. Until it is
  granted the snap cannot reach a stable channel.
- The first upload does not need a *new* release, but it does need an existing
  one. `release.yml` takes a `workflow_dispatch` with a tag, and every channel
  downloads `sha256sums.txt` from that tag's GitHub release before it builds
  -- the snap then fetches the archives themselves. So the tag, the release and
  its five assets all have to be there already. `v0.7.0` is, which is what makes
  it the one to dispatch. This is also how a channel that failed is re-run
  without inventing a version.

An unused registered name can be reclaimed by the store after a long enough
period of inactivity, so the registration alone is not a permanent hold —
publishing is.

## Chocolatey

The only publisher that does not run on ubuntu: `choco` is Windows-only, so
`publish-chocolatey` runs on `windows-latest`. Every run step is still bash, for
consistency with the others -- Git Bash is on the runner and so is choco.

`chocolateyinstall.ps1` points at the published release archive rather than
embedding the binary. Moderation prefers a package that downloads from the
vendor, and it keeps the bytes identical to every other channel.
`Install-ChocolateyZipPackage` refuses to extract anything whose SHA-256 does
not match the one rendered in, and `kargo.exe` landing in `tools` is shimmed
automatically, so nothing touches `PATH`.

Prereleases are skipped, and for a reason of its own: the community feed
normalises versions to SemVer 1.0, where a dotted prerelease label such as
`-rc.1` is not valid.

The downgrade guard reads `/api/v2/package/kargo`, which redirects to the
newest nupkg -- so the effective URL carries the version and no OData query is
needed. It is the status code that decides, not curl's exit status: `-w` writes
the effective URL even when the request failed, so only a 404 reads as "never
published" and any other answer is an inconclusive lookup, which refuses a
dispatch and lets a tag push through.

### One-time setup

- A **community.chocolatey.org account**, and its API key as a `CHOCO_API_KEY`
  secret. Without it the job skips with a warning.
- **Expect the first push to sit pending.** Moderation reviews a new package by
  hand and it is slow; the push succeeding is not the same as the package being
  installable. Later version bumps to an approved package are usually
  automatic.

## AUR and winget

Both render from the same script and the same `sha256sums.txt`, and both skip a
prerelease for the same reason as the tap: there is nowhere to put a release
candidate beside the stable version, and pacman's version comparison would read
an `-rc` as *newer* than the release it precedes.

They differ in where the result goes.

**AUR** is its own git host, so `publish-aur` pushes over SSH to
`aur@aur.archlinux.org`. It carries the same downgrade guard as the tap. The
package is `kargo-bin` rather than `kargo` because Akuity's CLI holds
`kargo-cli-bin` there; it `provides` and `conflicts` with `kargo` so a source
package can replace it later. `PKGBUILD` and `.SRCINFO` are **both** templates
and must stay in step — the AUR reads `.SRCINFO`, so a field changed in one and
not the other is invisible until someone installs. Everything that varies comes
from the same substitution, so only the static fields can drift.

**winget** manifests live in a repository we do not own, so `publish-winget`
forks `microsoft/winget-pkgs`, commits the three manifests and opens a pull
request. Microsoft reviews it, so this is the one channel with a queue in
front of it -- which is also why resuming takes three checks rather than one:

- **Merged**: the version's directory exists upstream, so there is nothing to do.
- **Open**: a review can sit for days, and the directory check cannot see it.
  A second pull request for the same version would be noise for the reviewers.
- **Interrupted after the push**: the branch is on our fork with no review
  attached, and a fresh commit would be rejected as a non-fast-forward. It is
  our fork and nobody is reviewing that branch, so it is replaced.

The checksum is upper case there and lower case everywhere else, which is why
the renderer has `{{sha256upper:...}}` — every manifest already in winget-pkgs
is upper case.

### One-time setup

Two repositories, both public, both empty to start:

- **`kargobuild/homebrew-tap`** — the name matters. Homebrew resolves
  `brew install kargobuild/tap/kargo` to `github.com/kargobuild/homebrew-tap`
  and the `homebrew-` prefix is how it does so.
- **`kargobuild/scoop-bucket`** — the name is free, since users add the bucket
  by URL.

Then a **`PACKAGING_TOKEN`** secret, at the organization or the repository
level — `secrets.PACKAGING_TOKEN` resolves either, and an organization secret
needs `kargo` in its repository-access list. A fine-grained PAT with
**Contents: read and write** on those two repositories and nothing else, and
with the organization as its resource owner.

Deliberately not this repository: the workflow runs here and already has
`GITHUB_TOKEN`, which cannot write outside it. That is the whole reason a second
token exists, and widening it to cover the source repository would only grow
what a leak reaches.

Until it is set, `publish-brew-scoop` skips with a warning and both satellites
keep pointing at the previous release. The same is true once the PAT expires,
which makes an expiry a missed channel rather than a failed release — and easy
to miss, since the only sign is the warning.

Two more secrets, each gating one job the same way:

- **`AUR_SSH_KEY`** — the private half of an SSH key registered on an
  aur.archlinux.org account. The AUR creates the package repository on first
  push, so nothing needs reserving there first.
- **`WINGET_TOKEN`** — a classic PAT with `public_repo`, used to fork
  winget-pkgs and open the pull request. It must be classic rather than
  fine-grained: forking an unrelated public repository is not something a
  fine-grained token can be scoped to.

The very first winget submission may need doing by hand, since a brand-new
package identifier gets more scrutiny than a version bump to an existing one.

### Why not the main Homebrew and Scoop registries

`kargo` in Homebrew core is [Akuity's GitOps
promoter](https://kargo.io/), and core formulae also want a notability bar and a
pull request into `homebrew-core`. A tap sidesteps both, and the formula inside
it is still called `kargo`.

Scoop's main bucket has no conflict — `kargo` is free there — but it wants a
pull request per release that a bucket of our own does not, so it is the same
shape of work for less control.

## npm

See [`npm/README.md`](npm/README.md). Different enough to be worth its own page:
six packages, a launcher that execs the native binary, and versions stamped at
publish rather than committed.
