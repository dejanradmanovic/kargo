//! Default toolchain and SDK versions used when scaffolding new projects.
//!
//! These are the single source of truth for every version `kargo new` and
//! `kargo init` write into a generated `Kargo.toml`. The project templates
//! reference them through `{{variable}}` placeholders rather than hardcoding
//! versions, so bumping a release only means editing this file.
//!
//! When bumping any of these, re-check the corresponding snippets in the book
//! under `docs/src/` — in particular `getting-started/templates.md`,
//! `reference/targets.md`, and the manifest examples in `guide/manifest.md`.

/// Default Kotlin version.
///
/// Tracks the latest stable Kotlin release — Kotlin has no LTS track, so
/// "latest stable" is the equivalent choice.
pub const DEFAULT_KOTLIN_VERSION: &str = "2.4.21";

/// Default JVM bytecode target.
///
/// Tracks the latest Java LTS feature release. `kargo build` fetches a
/// matching JDK if the host does not already have one new enough.
pub const DEFAULT_JAVA_TARGET: &str = "25";

/// Default Android `min-sdk`.
///
/// Deliberately conservative: this is a device-coverage decision, not a
/// freshness one, and 24 already clears the floor required by AndroidX and
/// Compose. Raising it drops real devices, so it moves independently of the
/// compile/target levels below.
pub const DEFAULT_ANDROID_MIN_SDK: u32 = 24;

/// Default Android `target-sdk`.
///
/// Google Play requires new apps and app updates to target API 36 or higher
/// as of 2026-08-31, so this is a submission floor rather than a preference.
pub const DEFAULT_ANDROID_TARGET_SDK: u32 = 36;

/// Default Android `compile-sdk`.
///
/// The highest API level kargo can currently install. API 37 ships only as
/// minor-versioned SDK packages (`platforms;android-37.0`, `37.1`, `37.2`)
/// with no bare `platforms;android-37`, which the integer `compile-sdk` field
/// and the `platforms;android-{n}` install path cannot express. Raising this
/// past 36 requires teaching the Android SDK layer about minor API levels.
pub const DEFAULT_ANDROID_COMPILE_SDK: u32 = 36;

/// Used by the `android` template for its `AppCompatActivity` dependency.
pub const DEFAULT_ANDROIDX_APPCOMPAT_VERSION: &str = "1.7.1";

/// Used by the `ktor` template.
pub const DEFAULT_KTOR_VERSION: &str = "3.6.2";

/// Used by the `ktor` template, which serializes through kotlinx.serialization.
pub const DEFAULT_KOTLINX_SERIALIZATION_VERSION: &str = "1.11.0";

/// The SLF4J backend the `ktor` template logs through.
pub const DEFAULT_LOGBACK_VERSION: &str = "1.5.38";

/// Used by the `spring` template.
///
/// The 3.x line, which is what runs on a current JDK; 4.x raises the Java
/// floor again and its starters are not yet what a new project gets by default.
pub const DEFAULT_SPRING_BOOT_VERSION: &str = "3.5.16";

// Invariants enforced at compile time, so an inconsistent bump cannot ship.
const _: () = assert!(
    DEFAULT_ANDROID_TARGET_SDK >= 36,
    "target-sdk is below Google Play's API 36 submission floor (since 2026-08-31)"
);
const _: () = assert!(
    DEFAULT_ANDROID_COMPILE_SDK >= DEFAULT_ANDROID_TARGET_SDK,
    "compile-sdk must be >= target-sdk"
);
const _: () = assert!(
    DEFAULT_ANDROID_MIN_SDK <= DEFAULT_ANDROID_TARGET_SDK,
    "min-sdk must be <= target-sdk"
);
