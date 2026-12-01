//! Choosing the compiler backend for a build.
//!
//! The default spawns `kotlinc`, which has no incremental compilation: every
//! build that compiles at all compiles the whole source set. `[build]
//! compiler-backend = "build-tools"` selects the Build Tools API instead,
//! which recompiles only what a change reached (kargo#215).
//!
//! Provisioning it needs the network and a JDK, so it happens here, before the
//! compile phase, and a failure is a warning rather than an error: the build
//! falls back to `kotlinc` and still produces the same output, only slower.

use kargo_compiler::buildtools;
use kargo_core::config::CompilerBackend;
use kargo_core::target::KotlinTarget;
use kargo_util::ui;

/// The oldest Kotlin whose Build Tools API the shim is written against.
///
/// 2.3 publishes an API of an earlier generation -- `CompilationService` and
/// configuration objects rather than 2.4's toolchain-and-builder shape -- and
/// the two have no common surface worth a second shim. The API is experimental
/// in Kotlin itself, so this floor is expected to move.
const MINIMUM_KOTLIN: (u64, u64) = (2, 4);

/// The build-tools backend, when it is both asked for and usable.
///
/// `None` means the build compiles the way it always has. Every `None` that is
/// not simply "nobody asked for it" explains itself on the stream, because a
/// backend that silently did not engage would look like one that did nothing.
pub(super) async fn provision(
    ctx: &crate::BuildContext,
    cache: &kargo_maven::cache::LocalCache,
) -> Option<buildtools::Toolchain> {
    if ctx.config.build.backend() != CompilerBackend::BuildTools {
        return None;
    }

    // The same two targets `dispatch::resolve` hands to the JVM compiler.
    if !matches!(ctx.target, KotlinTarget::Jvm | KotlinTarget::Android) {
        ui::status_warn(
            "Warning",
            &format!(
                "the build-tools backend compiles for the JVM, so {} is built with kotlinc",
                ctx.target
            ),
        );
        return None;
    }

    let kotlin = &ctx.preflight.toolchain.version;
    if (kotlin.major(), kotlin.minor()) < MINIMUM_KOTLIN {
        // Checked before anything is fetched: the implementation is a 58MB
        // download, and on an older version the shim would not compile
        // against the API anyway.
        tracing::debug!(
            "the build-tools backend needs Kotlin {}.{} or later, so {kotlin} is built with kotlinc",
            MINIMUM_KOTLIN.0,
            MINIMUM_KOTLIN.1
        );
        return None;
    }

    let repositories = kargo_resolver::resolver::build_repos(&ctx.manifest);
    let request = buildtools::provision::Request {
        cache,
        repositories: &repositories,
        kotlin_version: &ctx.preflight.toolchain.version.to_string(),
        kotlin_home: &ctx.preflight.toolchain.home,
        jdk_home: &ctx.preflight.jdk.home,
    };

    match buildtools::provision::ensure(request).await {
        Ok(toolchain) => Some(toolchain),
        Err(e) => {
            ui::status_warn(
                "Warning",
                &format!("the build-tools backend is unavailable, compiling with kotlinc instead: {e}"),
            );
            None
        }
    }
}
