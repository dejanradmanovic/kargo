# Contributing to Kargo

The full contributor guide lives in the Kargo Book:

**https://dejanradmanovic.github.io/kargo/contributing/index.html**

Source: [`docs/src/contributing/`](docs/src/contributing/).

## The short version

```bash
git clone https://github.com/dejanradmanovic/kargo.git
cd kargo
cargo build
cargo test --workspace
git config core.hooksPath .githooks     # run CI's gates before you push
```

Before opening a pull request, make sure these pass — they are hard CI gates:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Commits follow [Conventional Commits](https://www.conventionalcommits.org/), with
the crate name minus its `kargo-` prefix as the scope:

```text
feat(resolver): add nearest-wins conflict resolution
fix(core): handle empty source-set in manifest parsing
docs: restructure the book around task-oriented guides
```

Give your **pull request title** the same form. Pull requests are squash-merged,
so the title is the commit that lands on `main` and the line that reaches the
changelog; a CI check enforces it, and `scripts/check-conventional-subject.sh`
is the same check you can run locally. The `commit-msg` hook applies it to your
commits as you write them.

## Review

Every pull request is reviewed by [CodeRabbit](https://coderabbit.ai), and its
approval satisfies the single required review on `main`. Review threads are a
merge gate — all of them have to be resolved before the merge button works —
and resolving one is not agreeing with it: when a finding asks for something
the conventions refuse, say why and resolve the thread.

[`.coderabbit.yaml`](.coderabbit.yaml) holds the configuration, commented with
the reason for each setting; the flow, including why there is no `CODEOWNERS`,
is in [Review and
approval](docs/src/contributing/index.md#review-and-approval).

Looking for something to work on? [Implementation
Status](docs/src/status.md) lists what is built, what is partial, and what is
not started.
