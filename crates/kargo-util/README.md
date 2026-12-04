# kargo-build-util

A crate of [Kargo](https://github.com/kargobuild/kargo), a fast, modern build and dependency management tool for Kotlin.

Shared utilities for the Kargo crates: error types, filesystem helpers, process spawning, hashing and progress reporting.

It holds no domain logic, and depends on no other Kargo crate.

## Stability

This crate is an implementation detail of the `kargo` binary and its API changes
without notice between releases. Depend on it only if you are willing to track
those changes; the supported interface is the `kargo` command itself.

## License

Dual-licensed under [MIT](https://github.com/kargobuild/kargo/blob/main/LICENSE-MIT)
or [Apache-2.0](https://github.com/kargobuild/kargo/blob/main/LICENSE-APACHE), at
your option.
