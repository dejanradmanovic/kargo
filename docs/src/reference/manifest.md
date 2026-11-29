# Manifest Format

> Every section of `Kargo.toml`. All of them parse and validate today; the
> **Effect** column says whether a section currently changes a build. See
> [Implementation Status](../status.md), and [The Manifest](../guide/manifest.md)
> for the guided version.

Keys are kebab-case. Maps preserve sorted order when serialized, so generated
output is byte-stable.

| Section | Effect |
|---|---|
| [`[package]`](#package) | 🟢 Active |
| [`[targets]`](#targets) | 🟢 Active |
| [`[dependencies]`](#dependencies) | 🟢 Active |
| [`[dev-dependencies]`](#dev-dependencies) | 🟢 Active |
| [`[target.<name>.dependencies]`](#targetnamedependencies) | 🟢 Active |
| [`[flavor.<name>.dependencies]`](#flavornamedependencies) | 🟡 Parsed, not applied |
| [`[plugins]`](#plugins) | 🟢 Active |
| [`[ksp]`](#ksp) / [`[ksp-options]`](#ksp-options) | 🟢 Active |
| [`[kapt]`](#kapt) / [`[kapt-options]`](#kapt-options) | 🟢 Active |
| [`[build-config]`](#build-config) | 🟢 Active |
| [`[compose]`](#compose) | ⚪ Parsed |
| [`[flavors]`](#flavors) | 🟡 Parsed, not applied |
| [`[profile.<name>]`](#profilename) | 🟢 Active |
| [`[repositories]`](#repositories) | 🟢 Active |
| [`[toolchain]`](#toolchain) | 🟢 Active |
| [`[workspace]`](#workspace) | 🟡 Parsed, not orchestrated |
| [`[catalog]`](#catalog) | 🟡 Parsed, references unresolved |
| [`[test]`](#test) | ⚪ Parsed |
| [`[lint]`](#lint) / [`[format]`](#format) | ⚪ Parsed |
| [`[hooks]`](#hooks) | ⚪ Parsed |
| [`[signing]`](#signing) | ⚪ Parsed |
| [`[package.docker]`](#packagedocker) | ⚪ Parsed |

## `[package]`

| Key | Type | Required | Description |
|---|---|---|---|
| `name` | string | yes | Alphanumeric, `-`, `_`. Validated on load. |
| `version` | string | yes | Must parse as semver. |
| `kotlin` | string | yes | Exact Kotlin compiler version. |
| `group` | string | for publishing | Maven group id. |
| `main-class` | string | for `kargo run` | JVM entry point, e.g. `com.example.MainKt`. |
| `description` | string | no | Carried into the published POM. |
| `authors` | list | no | `"Name <email>"` entries. |
| `license` | string | no | SPDX identifier. |
| `repository` | string | no | Source repository URL. |
| `ksp-version` | string | no | Pins the KSP processor API version. |

```toml
[package]
name = "my-service"
group = "com.example"
version = "1.2.0"
kotlin = "2.4.21"
description = "Order processing service"
authors = ["Jane Doe <jane@example.com>"]
license = "Apache-2.0"
repository = "https://github.com/example/my-service"
main-class = "com.example.MainKt"
```

## `[targets]`

A map of target name to options. Names accept kebab-case or camelCase. See the
[Targets reference](targets.md) for the full list.

```toml
[targets.jvm]
java-target = "25"
```

```toml
[targets]
jvm = { java-target = "25" }
android = { min-sdk = 24, target-sdk = 36, compile-sdk = 36 }
ios-arm64 = {}
js = { module-kind = "es" }
```

| Key | Applies to | Description |
|---|---|---|
| `java-target` | `jvm`, `android` | Bytecode level, e.g. `"17"`, `"25"`. |
| `module-kind` | `js` | `"es"` or `"commonjs"`. |
| `min-sdk` | `android` | Minimum Android API level. |
| `target-sdk` | `android` | Android API level targeted. |
| `compile-sdk` | `android` | Android API level compiled against. |
| `cinterop` | native | C interop definitions, see [below](#targetnamecinteropname). |

Android requires `min-sdk <= target-sdk`; violating it fails validation.

## `[dependencies]`

A map of local alias to dependency. Three forms:

```toml
[dependencies]
# coordinate shorthand
kotlinx-coroutines-core = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"

# detailed
my-lib = { group = "com.example", artifact = "my-lib", version = "1.0.0" }

# catalog reference
ktor-server = { catalog = "ktor-server", bundle = true }
```

Detailed form keys:

| Key | Type | Description |
|---|---|---|
| `group` | string | Maven group id. Required. |
| `artifact` | string | Maven artifact id. Required. |
| `version` | string | Exact version. Empty means "from an imported BOM". |
| `scope` | string | `compile` (default), `runtime`, `provided`, `test`, `system`, `import`. |
| `optional` | bool | Not propagated to consumers. |
| `classifier` | string | For platform-specific artifacts. |
| `exclusions` | array of tables | `{ group, artifact }`; omit `artifact` for the whole group. |

```toml
[dependencies.jackson-databind]
group = "com.fasterxml.jackson.core"
artifact = "jackson-databind"
version = "2.16.1"

[[dependencies.jackson-databind.exclusions]]
group = "org.slf4j"
artifact = "slf4j-log4j12"
```

Catalog form keys: `catalog` (the entry name) and `bundle` (whether the name
refers to a bundle).

## `[dev-dependencies]`

Identical shape. On the test compile and runtime classpath only; never published.

## `[target.<name>.dependencies]`

Dependencies that apply only when building that target.

```toml
[target.jvm.dependencies]
ktor-client-okhttp = "io.ktor:ktor-client-okhttp:2.3.0"

[target.ios.dependencies]
ktor-client-darwin = "io.ktor:ktor-client-darwin:2.3.0"
```

## `[flavor.<name>.dependencies]`

> 🟡 Parsed, not yet applied to builds.

```toml
[flavor.free.dependencies]
ad-sdk = "com.example:ad-sdk:2.0.0"
```

Note the singular `flavor` here, versus plural `flavors` for definitions.

## `[plugins]`

Kotlin compiler plugins by id. A bare string, or a table with a version.

```toml
[plugins]
serialization = "org.jetbrains.kotlin.plugin.serialization"
parcelize = { id = "org.jetbrains.kotlin.plugin.parcelize", version = "2.4.21" }
```

Without `version`, the plugin tracks `package.kotlin`.

## `[ksp]`

KSP annotation processors, in dependency form.

```toml
[ksp]
room-compiler = "androidx.room:room-compiler:2.6.1"
```

## `[ksp-options]`

String options passed to KSP processors.

```toml
[ksp-options]
"room.schemaLocation" = "build/schemas"
"room.incremental" = "true"
```

## `[kapt]`

KAPT annotation processors, for libraries that have not moved to KSP.

```toml
[kapt]
dagger-compiler = "com.google.dagger:dagger-compiler:2.59.2"
```

Each entry runs as a javax annotation processor in one `kotlinc` pass before the
main compile. That pass generates a Java stub for every Kotlin source in the
target — not only the annotated ones — runs the processors over the stubs, and
writes what they generate to `build/<target>/<profile>/generated/kapt/sources`,
which the main compilation then compiles alongside your own code. The stubs stay
in `generated/kapt/stubs`: they are what a processor actually sees, so they are
the first place to look when one misreads a declaration.

Only what this section declares runs. A processor that some dependency happens
to register on the compile classpath does not, which is the opposite of Gradle's
pre-4.6 behaviour and matches `kapt { includeCompileClasspath = false }`.

Two settings are fixed on, because KAPT is close to unusable without them:
`correctErrorTypes`, so code that references a generated type resolves, and
`mapDiagnosticLocations`, so a processor's diagnostics point at the Kotlin source
you wrote rather than at a stub you have never seen. A processor that fails is
reported with its own name and diagnostic, exiting
[101](commands.md#exit-codes).

Known limitations, all of them KAPT-only:

- **No incremental processing.** Every build that changes a source runs the full
  pass over the whole target. KSP processes only what changed.
- **No `javac` options.** There is no manifest key for the `javacOption` KAPT
  accepts; `[kapt-options]` reaches the processors, not javac.
- **Deprecated upstream.** KAPT is in maintenance mode in favour of KSP, and
  does not see new Kotlin language features. Prefer [`[ksp]`](#ksp) whenever a
  processor offers both.

## `[kapt-options]`

Options for the KAPT processors, passed as `-A<key>=<value>` the same way a
`javac` invocation would pass them.

```toml
[kapt-options]
"dagger.fastInit" = "enabled"
```

## `[build-config]`

Compile-time constants emitted into a generated `BuildConfig` object. Values are
strings and support `${env:…}` interpolation.

```toml
[build-config]
API_VERSION = "v2"
TELEMETRY_ENABLED = "false"
```

Merged with [flavor](#flavors) `build-config`, flavors taking precedence.

## `[compose]`

> ⚪ Parsed; the compiler plugin is not applied yet.

```toml
[compose]
enabled = true
```

See [Compose Multiplatform](../guide/compose.md).

## `[flavors]`

> 🟡 Parsed and validated; not applied to builds.

```toml
[flavors]
dimensions = ["tier", "environment"]
default = { tier = "paid", environment = "staging" }
exclude = [{ tier = "free", environment = "production" }]

[flavors.tier.free]
build-config = { IS_PAID = "false" }
application-id-suffix = ".free"

[flavors.tier.paid.signing]
keystore = "release.keystore"
key-alias = "paid-release"
store-password-cmd = "op read 'op://Dev/Keystore/password'"
```

| Key | Type | Description |
|---|---|---|
| `dimensions` | list | Ordered axes. Order determines variant naming. |
| `default` | table | Flavor per dimension, used when none is specified. |
| `exclude` | array of tables | Combinations that do not exist. |

Per-flavor keys, under `[flavors.<dimension>.<flavor>]`:

| Key | Type | Description |
|---|---|---|
| `build-config` | table | Constants for this flavor. |
| `application-id-suffix` | string | Appended to the application id. |
| `signing` | table | `keystore`, `key-alias`, `store-password-cmd`. |

See [Flavors and Variants](../guide/flavors.md).

## `[profile.<name>]`

```toml
[profile.dev]
debug = true
optimization = false

[profile.release]
debug = false
optimization = true
compiler-args = ["-Xjvm-default=all"]
```

| Key | Type | Description |
|---|---|---|
| `debug` | bool | Emit debug symbols. |
| `optimization` | bool | Enable compiler optimizations. |
| `compiler-args` | list | Extra flags passed to the compiler verbatim. |

`dev` and `release` exist without being declared. Any other name defines a custom
profile. See [Build Profiles](../guide/profiles.md).

## `[repositories]`

A map of name to URL or table. Maven Central is always available and tried last.

```toml
[repositories]
google = "https://maven.google.com"
internal = { url = "https://nexus.example.com/maven", username = "${env:NEXUS_USER}", password = "${env:NEXUS_PASS}" }
shared = { url = "https://nexus.example.com/maven", auth = "my-nexus" }
```

| Key | Type | Description |
|---|---|---|
| `url` | string | Repository base URL. Required in table form. |
| `username` | string | Basic auth user. Use `${env:…}`. |
| `password` | string | Basic auth password or token. Use `${env:…}`. |
| `auth` | string | Name of a `[credentials.*]` entry in [global config](config.md). |

## `[toolchain]`

```toml
[toolchain]
jdk = "25"
kotlin-mirror = "https://mirror.example.com/kotlin"
auto-download = true
```

| Key | Type | Description |
|---|---|---|
| `jdk` | string | A major version, or an absolute path. |
| `kotlin-mirror` | string | Alternative to the JetBrains release archive. |
| `auto-download` | bool | Default `true`. Set `false` for air-gapped builds. |

See [Toolchains](../guide/toolchains.md).

## `[workspace]`

> 🟡 Parsed; member builds are not orchestrated yet.

```toml
[workspace]
members = ["app", "shared", "libs/*"]
exclude = ["experimental"]
```

Globs are supported in `members`. A workspace root usually has no `[package]`.
See [Workspaces](../guide/workspaces.md).

## `[catalog]`

> 🟡 Parsed; `{ catalog = … }` references are not resolved yet.

```toml
[catalog.versions]
ktor = "2.3.0"

[catalog.libraries]
ktor-server-core = { group = "io.ktor", artifact = "ktor-server-core", version.ref = "ktor" }
ktor-client-core = { group = "io.ktor", artifact = "ktor-client-core", version = "2.3.0" }

[catalog.bundles]
ktor-server = ["ktor-server-core", "ktor-server-netty"]

[catalog.plugins]
serialization = { id = "org.jetbrains.kotlin.plugin.serialization", version.ref = "kotlin" }
```

| Subsection | Shape |
|---|---|
| `versions` | name to version string |
| `libraries` | name to `{ group, artifact, version or version.ref }` |
| `bundles` | name to a list of library names |
| `plugins` | name to `{ id, version or version.ref }` |

See [Version Catalogs](../guide/version-catalogs.md).

## `[test]`

> ⚪ Parsed; coverage is not implemented.

```toml
[test.coverage]
engine = "kover"
min-line = 80
min-branch = 70
exclude = ["**/generated/**", "**/BuildConfig.*"]
```

| Key | Type | Description |
|---|---|---|
| `engine` | string | `kover` or `jacoco`. |
| `min-line` | integer | Fail below this line coverage percentage. |
| `min-branch` | integer | Fail below this branch coverage percentage. |
| `exclude` | list | Glob patterns excluded from measurement. |

## `[lint]`

> ⚪ Parsed; the linter is not implemented.

```toml
[lint]
rules = ["naming", "style", "complexity"]
severity = "warning"
```

See the [Lint Rules reference](lint-rules.md).

## `[format]`

> ⚪ Parsed; the formatter is not implemented.

```toml
[format]
style = "official"
indent = 4
max-line-length = 120
```

## `[hooks]`

> ⚪ Parsed; no lifecycle phase dispatches hooks yet.

A map of phase name to a list of commands.

```toml
[hooks]
pre-build = ["fmt --check", "lint"]
post-compile = ["./scripts/generate-openapi.sh"]
post-test = ["coverage-report"]
```

Phase names are listed in [Plugins and Hooks](../guide/plugins.md#hook-points).

## `[signing]`

> ⚪ Parsed; publishing is not implemented.

```toml
[signing]
gpg-key = "${env:GPG_KEY_ID}"
gpg-password = "${env:GPG_PASSPHRASE}"
```

## `[package.docker]`

> ⚪ Parsed; packaging is not implemented.

```toml
[package.docker]
base-image = "eclipse-temurin:25-jre-alpine"
ports = [8080]
entrypoint = "java -jar /app/app.jar"
labels = { maintainer = "team@example.com" }
```

## `[target.<name>.cinterop.<name>]`

> ⚪ Parsed; CInterop is not implemented.

```toml
[target.ios-arm64.cinterop.mylib]
def-file = "src/nativeInterop/cinterop/mylib.def"
headers = ["include/mylib.h"]
compiler-opts = ["-Iinclude"]
linker-opts = ["-L/usr/local/lib", "-lmylib"]
```

## `[source-sets.<name>]`

> ⚪ Planned — overriding the conventional layout.

```toml
[source-sets.jvmMain]
kotlin = ["legacy/src/java"]
resources = ["legacy/src/resources"]
depends-on = ["commonMain"]
```

See the [Source Sets reference](source-sets.md).

## Environment interpolation

Any string value may contain `${env:VAR}`, resolved before TOML parsing from
`.kargo.env` and then the process environment. An unresolved reference is an
error naming the variable.

```toml
[repositories]
internal = { url = "${env:NEXUS_URL}", username = "${env:NEXUS_USER}", password = "${env:NEXUS_PASS}" }
```

## Validation

Checked when the manifest loads, before any build work:

- `package.name` is non-empty and contains only alphanumerics, `-`, and `_`
- `package.version` parses as semver
- Android `min-sdk <= target-sdk`
- Target names are recognized
- `[flavors] default` and `exclude` reference declared dimensions and flavors

Failures report the offending key rather than a generic parse error.
