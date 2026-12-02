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
use kargo_compiler::daemon::{self, Daemon};
use kargo_core::config::CompilerBackend;
use kargo_core::target::KotlinTarget;
use kargo_toolchain::version::KotlinVersion;
use kargo_util::ui;

/// The oldest Kotlin whose Build Tools API the shim is written against.
///
/// 2.3 publishes an API of an earlier generation -- `CompilationService` and
/// configuration objects rather than 2.4's toolchain-and-builder shape -- and
/// the two have no common surface worth a second shim. The API is experimental
/// in Kotlin itself, so this floor is expected to move.
const MINIMUM_KOTLIN: (u64, u64) = (2, 4);

/// The daemon this build may compile in, or `None` for a fresh JVM.
///
/// One decision for both backends, because the question is the same either
/// way and the answer has to be: a build that asked for no daemon must not
/// get one through whichever path it happens to take.
pub(super) fn daemon(ctx: &crate::BuildContext) -> Option<Daemon> {
    if !ctx.config.build.daemon_allowed() {
        tracing::debug!("compiling in a fresh JVM: the daemon is turned off");
        return None;
    }

    Some(Daemon::for_identity(&daemon::Identity {
        kotlin_version: &ctx.preflight.toolchain.version.to_string(),
        jdk_home: &ctx.preflight.jdk.home,
        jvm_args: &[],
    }))
}

/// Why this build is not a candidate for the backend, or `None` when it is.
///
/// Checked before anything is fetched: the implementation is a 58MB download,
/// and on an older Kotlin the shim would not compile against the API anyway.
fn not_a_candidate(backend: CompilerBackend, target: KotlinTarget, kotlin: &KotlinVersion) -> Option<String> {
    if backend != CompilerBackend::BuildTools {
        return Some("the configured backend is the kotlinc launcher".to_string());
    }

    // The same two targets `dispatch::resolve` hands to the JVM compiler.
    if !matches!(target, KotlinTarget::Jvm | KotlinTarget::Android) {
        return Some(format!(
            "the backend compiles for the JVM, and this build is for {target}"
        ));
    }

    if (kotlin.major(), kotlin.minor()) < MINIMUM_KOTLIN {
        return Some(format!(
            "the backend needs Kotlin {}.{} or later, and this build uses {kotlin}",
            MINIMUM_KOTLIN.0, MINIMUM_KOTLIN.1
        ));
    }
    None
}

/// The build-tools backend, when it is both asked for and usable.
///
/// `None` means the build compiles the way it always has. Every `None` that is
/// not simply "nobody asked for it" explains itself on the stream, because a
/// backend that silently did not engage would look like one that did nothing.
pub(super) async fn provision(
    ctx: &crate::BuildContext,
    cache: &kargo_maven::cache::LocalCache,
    daemon: Option<Daemon>,
) -> Option<buildtools::Toolchain> {
    let kotlin = &ctx.preflight.toolchain.version;
    if let Some(reason) = not_a_candidate(ctx.config.build.backend(), ctx.target, kotlin) {
        // Logged, not announced. None of these is actionable from a build's
        // output, and a warning on every build of a project that will never
        // use the backend is noise.
        tracing::debug!("compiling with kotlinc: {reason}");
        return None;
    }

    let repositories = kargo_resolver::resolver::build_repos(&ctx.manifest);
    let request = buildtools::provision::Request {
        cache,
        repositories: &repositories,
        kotlin_version: &ctx.preflight.toolchain.version.to_string(),
        kotlin_home: &ctx.preflight.toolchain.home,
        jdk_home: &ctx.preflight.jdk.home,
        daemon,
    };

    or_fallback(buildtools::provision::ensure(request).await)
}

/// The provisioned backend, or `None` after saying why there is none.
///
/// A failure here is worth announcing, unlike the quiet skips above: the user
/// has reason to expect the faster path, and what went wrong is usually
/// actionable -- a cache that needs `kargo fetch`, or a JDK without `javac`.
fn or_fallback(provisioned: miette::Result<buildtools::Toolchain>) -> Option<buildtools::Toolchain> {
    match provisioned {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_that_asked_for_no_daemon_gets_none() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx =
            crate::ops_build::tests::fixture::context(tmp.path(), crate::ops_build::tests::fixture::manifest(""));
        ctx.config.build.daemon = false;

        assert!(
            daemon(&ctx).is_none(),
            "an opt-out that left a JVM running would be worse than no opt-out"
        );
    }

    #[test]
    fn a_build_gets_a_daemon_scoped_to_its_toolchain() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = crate::ops_build::tests::fixture::context(tmp.path(), crate::ops_build::tests::fixture::manifest(""));

        let daemon = daemon(&ctx).expect("the daemon is on unless something says otherwise");

        assert!(
            daemon
                .description
                .contains(&ctx.preflight.toolchain.version.to_string()),
            "a daemon holds one compiler, and the report has to say which: {}",
            daemon.description
        );
        assert!(
            daemon.run_dir.starts_with(kargo_util::dirs_path().join("daemon")),
            "it lives under the Kargo home, where `cache stats` looks for it: {}",
            daemon.run_dir.display()
        );
    }

    fn kotlin(major: u64, minor: u64) -> KotlinVersion {
        KotlinVersion::new(major, minor, 0)
    }

    #[test]
    fn a_backend_that_would_not_provision_hands_the_build_to_kotlinc() {
        let failed = Err(kargo_util::errors::KargoError::Resolution {
            message: "kotlin-build-tools-impl is not in any configured repository".into(),
        }
        .into());

        assert!(
            or_fallback(failed).is_none(),
            "a jar that will not download is a slower build, not a failed one"
        );
    }

    #[test]
    fn a_jvm_build_on_a_recent_kotlin_is_a_candidate() {
        assert_eq!(
            not_a_candidate(CompilerBackend::BuildTools, KotlinTarget::Jvm, &kotlin(2, 4)),
            None,
            "this is the shape the backend exists for, so nothing may stand in its way"
        );
        assert_eq!(
            not_a_candidate(CompilerBackend::BuildTools, KotlinTarget::Android, &kotlin(2, 5)),
            None,
            "Android compiles through the same JVM compiler, so it qualifies too"
        );
    }

    #[test]
    fn the_configured_cli_backend_is_respected() {
        let reason = not_a_candidate(CompilerBackend::Cli, KotlinTarget::Jvm, &kotlin(2, 4))
            .expect("the user asked for the launcher");

        assert!(
            reason.contains("kotlinc"),
            "an opt-out that silently did not apply would be worse than no opt-out: {reason}"
        );
    }

    #[test]
    fn a_kotlin_older_than_the_api_is_not_a_candidate() {
        let reason = not_a_candidate(CompilerBackend::BuildTools, KotlinTarget::Jvm, &kotlin(2, 3))
            .expect("2.3 publishes an API of an earlier shape");

        assert!(
            reason.contains("2.3.0"),
            "the version that fell short is the useful half of the reason: {reason}"
        );
    }

    #[test]
    fn the_floor_is_a_minor_version_not_a_patch() {
        assert_eq!(
            not_a_candidate(
                CompilerBackend::BuildTools,
                KotlinTarget::Jvm,
                &KotlinVersion::new(MINIMUM_KOTLIN.0, MINIMUM_KOTLIN.1, 0)
            ),
            None,
            "the floor is the first release of that minor, not a later patch of it"
        );
    }

    #[test]
    fn a_non_jvm_target_is_not_a_candidate() {
        let reason = not_a_candidate(CompilerBackend::BuildTools, KotlinTarget::Js, &kotlin(2, 4))
            .expect("the backend compiles for the JVM");

        assert!(
            reason.contains("js"),
            "the target that cannot use it belongs in the reason: {reason}"
        );
    }
}
