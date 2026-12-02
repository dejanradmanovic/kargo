# Project Templates

> **Status:** 🟢 Implemented — all five templates work. They are embedded in the binary, so scaffolding needs no network.

`kargo new` and `kargo init` both take a `--template` (short `-t`) flag:

```bash
kargo new my-app                       # jvm (default)
kargo new my-lib     --template lib
kargo new my-shared  --template kmp
kargo new my-ui      --template cmp
kargo new my-droid   --template android
```

| Template | Produces | Targets |
|---|---|---|
| [`jvm`](#jvm-default) | JVM application with an entry point | `jvm` |
| [`lib`](#lib) | JVM library, no entry point | `jvm` |
| [`kmp`](#kmp) | Kotlin Multiplatform library | `jvm`, `ios-arm64`, `ios-simulator-arm64` |
| [`cmp`](#cmp) | Compose Multiplatform app | `jvm`, `android`, `ios-arm64`, `ios-simulator-arm64` |
| [`android`](#android) | Android application | `android` |

Every template pins the same defaults: Kotlin **2.4.21**, `java-target` **25**,
Android `min-sdk` **24** and `compile-sdk`/`target-sdk` **36**. These track the
current stable Kotlin release and the current Java LTS; the Android floor is
deliberately conservative for device coverage.

## `new` versus `init`

| | `kargo new <name>` | `kargo init` |
|---|---|---|
| Creates a directory | Yes, named `<name>` | No, uses the current one |
| Writes source files | Yes | No |
| Overwrites existing files | N/A | Never |

`kargo init` is the one to use on an existing codebase: it writes `Kargo.toml`,
`Kargo.lock`, `.gitignore`, and `.kargo.env`, and leaves your sources alone. Point
the manifest at your existing layout afterward if it does not match the
[conventional one](project-layout.md).

```bash
cd existing-kotlin-project
kargo init --template kmp
```

## `jvm` (default)

A runnable application with a working test suite.

```toml
[package]
name = "my-app"
group = "com.example"
version = "0.1.0"
kotlin = "2.4.21"
main-class = "com.example.MainKt"

[targets.jvm]
java-target = "25"

[dependencies]

[dev-dependencies]
kotlin-test = "org.jetbrains.kotlin:kotlin-test:2.4.21"
```

```text
src/
├── main/kotlin/com/example/Main.kt          # greet() + main()
├── main/resources/application.properties
└── test/kotlin/com/example/MainTest.kt      # three passing tests
```

Start here for CLIs, servers, and anything with a `main`.

## `lib`

The same shape without an entry point: no `main-class`, no `main()`, no resources.
`src/main/kotlin/Lib.kt` holds a single exported function to replace.

Use it for code you intend to [publish](../guide/publishing.md). Libraries should
commit `Kargo.toml` but think twice about committing `Kargo.lock` — see
[Dependencies](../guide/dependencies.md#should-you-commit-the-lockfile).

## `kmp`

A Kotlin Multiplatform library targeting the JVM and iOS:

```toml
[targets]
jvm = { java-target = "25" }
ios-arm64 = {}
ios-simulator-arm64 = {}
```

```text
src/
├── commonMain/kotlin/Greeting.kt     # shared code
├── commonMain/resources/
├── commonTest/kotlin/
├── jvmMain/kotlin/
├── jvmTest/kotlin/
├── iosMain/kotlin/
└── iosTest/kotlin/
```

Shared code goes in `commonMain`. Platform code goes in `jvmMain` or `iosMain` and
fills in `expect` declarations. Add more targets with a line in `[targets]` and a
matching directory — see [Kotlin Multiplatform](../guide/multiplatform.md).

## `cmp`

Compose Multiplatform across JVM, Android, iOS, and desktop, with
`[compose] enabled = true` already set:

```toml
[targets]
jvm = { java-target = "25" }
android = { min-sdk = 24, target-sdk = 36, compile-sdk = 36 }
ios-arm64 = {}
ios-simulator-arm64 = {}

[compose]
enabled = true
```

`src/commonMain/kotlin/App.kt` contains a centered `Text` composable to build on,
and per-platform source sets (`jvmMain`, `androidMain`, `iosMain`, `desktopMain`)
are scaffolded for the entry points each platform needs.

Kargo fetches the Compose compiler plugin itself — there is no plugin block to
declare. See [Compose Multiplatform](../guide/compose.md).

## `android`

An Android-only application: `AndroidManifest.xml`, a `MainActivity`, and a `res/`
directory.

```toml
[targets.android]
min-sdk = 24
target-sdk = 36
compile-sdk = 36
```

```text
src/
├── main/AndroidManifest.xml
├── main/kotlin/MainActivity.kt
├── main/res/
└── test/kotlin/
```

`MainActivity` extends `AppCompatActivity`, so the template declares
`androidx.appcompat:appcompat` and Google's Maven repository alongside it —
AndroidX is not published to Maven Central.

Kargo locates your Android SDK through `ANDROID_HOME`, `ANDROID_SDK_ROOT`, or
`ANDROID_SDK` in [`.kargo.env`](../guide/secrets.md), and installs the platform for
`compile-sdk` if it is missing. That platform's `android.jar` is what
`android.os.Bundle` and the rest of `android.*` resolve against.

> **Status:** 🟡 The Android target compiles Kotlin against the platform JAR and
> `.aar` dependencies. Resource compilation, manifest merging, and APK or AAB
> packaging are [planned](../status.md).

## Choosing between them

| You are building | Template |
|---|---|
| A CLI or server | `jvm` |
| A library for other JVM projects | `lib` |
| Logic shared between an iOS and an Android app | `kmp` |
| An app with one UI across platforms | `cmp` |
| An Android-only app | `android` |

Nothing is locked in. Templates only write the first version of your manifest —
adding a target later is one line in `[targets]`.

## Custom templates

> **Status:** ⚪ Planned.

Project templates are TOML documents describing a manifest, directories, and files
with `{{placeholder}}` substitution. Loading them from a path or a Git repository is
planned:

```bash
kargo new my-app --template ./company-template.toml
kargo new my-app --template github:acme/kargo-templates#service
```
