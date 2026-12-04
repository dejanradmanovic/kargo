# kargo-build-plugin

A crate of [Kargo](https://github.com/kargobuild/kargo), a fast, modern build and dependency management tool for Kotlin.

The intended home of Kargo's plugin system.

**Not implemented yet.** The crate is published so the workspace releases as one version; today it is a skeleton with no plugin loading or hook dispatch.

## Stability

This crate is an implementation detail of the `kargo` binary and its API changes
without notice between releases. Depend on it only if you are willing to track
those changes; the supported interface is the `kargo` command itself.

## License

Dual-licensed under [MIT](https://github.com/kargobuild/kargo/blob/main/LICENSE-MIT)
or [Apache-2.0](https://github.com/kargobuild/kargo/blob/main/LICENSE-APACHE), at
your option.
