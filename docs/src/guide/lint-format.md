# Linting and Formatting

> **Status:** ⚪ Planned — `[lint]` and `[format]` parse today, and the `kargo-lint` crate is scaffolded, but `kargo lint`, `kargo fmt`, and `kargo fix` are not implemented. This page describes the intended behavior. See [Implementation Status](../status.md).

Linting and formatting are built in. There is no plugin to add, no second tool to
version, and no separate configuration file.

```bash
kargo lint          # report problems
kargo lint --fix    # fix what can be fixed
kargo fmt           # format
kargo fmt --check   # verify formatting, for CI
kargo fix           # apply every auto-fixable suggestion
```

## Why in the build tool

A linter that ships with the build tool shares the build's parsed sources,
dependency graph, and configuration. That means one pass over the code instead of
three, and no possibility of your linter and your compiler disagreeing about which
Kotlin version they are reading.

It also means one fewer thing to install, pin, and upgrade in lockstep.

## Configuring rules

```toml
[lint]
rules = ["naming", "style", "complexity", "performance", "correctness"]
severity = "warning"
```

| Category | Catches |
|---|---|
| `naming` | Class, function, property, and constant naming conventions |
| `style` | Brace placement, spacing, import order, trailing commas |
| `complexity` | Long functions, deep nesting, high cyclomatic complexity |
| `performance` | Needless allocation, inefficient collection use, deprecated APIs |
| `correctness` | Unreachable code, unused values, suspicious comparisons |

`severity` sets the default level: `error` fails the command, `warning` reports
and succeeds, `info` is advisory only.

Start with `naming` and `style` — they are mechanical and uncontroversial.
`complexity` on an existing codebase produces a large list on day one; introduce
it at `info`, work the list down, then promote it to `warning`.

The full rule list is in the [Lint Rules reference](../reference/lint-rules.md).

## Formatting

```toml
[format]
style = "official"
indent = 4
max-line-length = 120
```

| Key | Values | Default |
|---|---|---|
| `style` | `official` | `official` |
| `indent` | spaces per level | `4` |
| `max-line-length` | columns | `120` |

The default is the [Kotlin coding
conventions](https://kotlinlang.org/docs/coding-conventions.html). Formatting is
not a place to be creative: pick the standard, run it on save, and stop thinking
about it.

```bash
kargo fmt           # rewrite files
kargo fmt --check   # exit non-zero if anything is unformatted
```

`--check` prints a diff of what it would change, so a CI failure tells you what to
run rather than only that something is wrong.

The formatter preserves comment placement and blank-line structure where it can.
Reformatting a file should produce a small diff, not a wholesale rewrite — a
formatter that churns unrelated lines makes every review harder.

## Auto-fixing

```bash
kargo lint --fix    # fix lint violations
kargo fix           # everything auto-fixable, lint and format
```

Only unambiguous fixes are applied: an import order, a redundant qualifier, a
missing trailing comma. Anything requiring a judgment call is reported, not
changed. A tool that guesses at intent produces diffs you have to review line by
line, which defeats the purpose.

Commit before running `--fix` on a large codebase, so the result is one reviewable
diff.

## Output formats

```bash
kargo lint --format text     # colored terminal output (default)
kargo lint --format json     # machine-readable
kargo lint --format sarif    # for GitHub code scanning and similar
```

SARIF is what makes findings appear inline on a pull request:

```yaml
- run: kargo lint --format sarif > results.sarif
- uses: github/codeql-action/upload-sarif@v3
  with:
    sarif_file: results.sarif
```

## In CI

```bash
kargo fmt --check
kargo lint
```

Keep them separate from the build. A formatting failure should not hide a compile
error, and a 30-second lint job that fails fast is more useful than a 10-minute
build that fails at the end for a missing newline.

See [Continuous Integration](ci.md).

## With editors

> **Status:** ⚪ Planned — see [Editors and IDEs](ide.md).

`kargo lsp` surfaces lint diagnostics inline and offers the auto-fixes as code
actions, so problems appear as you type rather than when CI tells you.

## Custom rules

> **Status:** ⚪ Planned.

Project-specific rules via [script plugins](plugins.md#script-plugins):

```toml
[lint.custom]
no-println = "lint-rules/no-println.rhai"
```

For enforcing conventions a general-purpose linter cannot know about: an internal
API that must not be called from a particular module, a logging facade that must
be used instead of `println`.

## Next

- [Lint Rules reference](../reference/lint-rules.md) — every rule
- [Continuous Integration](ci.md)
- [Plugins and Hooks](plugins.md)
