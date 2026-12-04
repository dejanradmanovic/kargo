# Packaging

Distribution metadata for the channels that are not the GitHub release itself.
`release.yml` owns all of it; nothing here is edited by hand per release.

| Directory | Channel | Shape |
|---|---|---|
| `npm/` | npmjs.com | Six real packages. Binaries are **restaged** into them. |
| `homebrew/` | `kargobuild/homebrew-tap` | A template. Carries a URL and a checksum. |
| `scoop/` | `kargobuild/scoop-bucket` | A template. Carries a URL and a checksum. |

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

### One-time setup

Two repositories, both public, both empty to start:

- **`kargobuild/homebrew-tap`** — the name matters. Homebrew resolves
  `brew install kargobuild/tap/kargo` to `github.com/kargobuild/homebrew-tap`
  and the `homebrew-` prefix is how it does so.
- **`kargobuild/scoop-bucket`** — the name is free, since users add the bucket
  by URL.

Then a **`PACKAGING_TOKEN`** repository secret: a fine-grained PAT with
**Contents: read and write** on those two repositories and nothing else.
`GITHUB_TOKEN` cannot write outside this repository, which is why a separate
token exists at all. Until it is set, `publish-brew-scoop` skips with a warning
and both satellites keep pointing at the previous release.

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
