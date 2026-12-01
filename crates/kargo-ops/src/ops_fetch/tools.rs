//! The jars Kargo provisions for itself, outside any resolution.
//!
//! The JUnit console launcher `kargo test` runs tests with and the KSP
//! toolchain annotation processing invokes are not dependencies: they are
//! pinned constants and release archives, in no manifest and no lockfile. So
//! `fetch` could not acquire them, and the first `kargo test` or first KSP
//! build on any fresh checkout reached a repository with a complete lockfile
//! and a full cache sitting right there -- with `--offline` unable to help,
//! because nothing could have put them in the cache ahead of time (kargo#227).
//!
//! [`needed`] is read from both ends, which is the point: [`provision`]
//! downloads it so a later command needs no network, and [`prune`](super::prune)
//! keeps it so the fetch that just acquired it does not delete it again. The
//! two were answering the same question from opposite directions and only
//! pruning had an answer.

use kargo_compiler::buildtools;
use kargo_compiler::plugins;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_maven::repository::Repository;
use kargo_resolver::resolver::ResolutionResult;

use crate::ops_test::{JUNIT_PLATFORM_GROUP, JUNIT_PLATFORM_STANDALONE, JUNIT_PLATFORM_VERSION};

/// One cached artifact, as the cache identifies it.
pub(super) type Coord = (String, String, String);

/// What acquiring the tool jars needs to know.
pub(super) struct Request<'a> {
    pub(super) manifest: &'a Manifest,
    pub(super) result: &'a ResolutionResult,
    pub(super) cache: &'a LocalCache,
    pub(super) repos: &'a [Repository],
}

/// Every tool jar this project's commands will provision.
///
/// The KSP2 coroutines version here comes from a cached POM, so on a cold
/// cache this list names the fallback version rather than the one a provision
/// will settle on. That costs an over-count in the line [`provision`] reports
/// and nothing else: the jar is kept by the next fetch's keep set, which runs
/// after the POM is on disk.
pub(super) fn needed(manifest: &Manifest, result: &ResolutionResult, cache: &LocalCache) -> Vec<Coord> {
    let mut coords = Vec::new();

    if needs_launcher(result) {
        coords.push((
            JUNIT_PLATFORM_GROUP.into(),
            JUNIT_PLATFORM_STANDALONE.into(),
            JUNIT_PLATFORM_VERSION.into(),
        ));
    }

    if let Some(version) = ksp_version(manifest) {
        coords.extend(plugins::auto_provisioned_ksp_jars(&version, cache));
    }

    // Only what the build-tools backend has already provisioned, which is why
    // this needs no reading of `[build] compiler-backend`: a machine that
    // never selected the backend has nothing cached to name.
    coords.extend(buildtools::provisioned_jars(&manifest.package.kotlin, cache));

    coords
}

/// Download the tool jars this project's commands provision for themselves,
/// and report how many arrived.
///
/// Through the same `ensure_*` functions the commands use rather than through
/// [`super::fetching`]: the launcher is cache-first by coordinate, and KSP2's
/// jars come from a GitHub release archive instead of a repository, so neither
/// is reachable from a list of Maven coordinates alone.
pub(super) async fn provision(request: &Request<'_>) -> miette::Result<u32> {
    let wanted = needed(request.manifest, request.result, request.cache);
    let missing: Vec<Coord> = wanted.into_iter().filter(|c| !is_cached(c, request.cache)).collect();
    if missing.is_empty() {
        return Ok(0);
    }

    if needs_launcher(request.result) {
        plugins::ensure_maven_jar(
            request.cache,
            request.repos,
            (JUNIT_PLATFORM_GROUP, JUNIT_PLATFORM_STANDALONE, JUNIT_PLATFORM_VERSION),
        )
        .await?;
    }

    if let Some(version) = ksp_version(request.manifest) {
        plugins::ensure_ksp_toolchain(request.cache, request.repos, &version).await?;
    }

    Ok(missing.iter().filter(|c| is_cached(c, request.cache)).count() as u32)
}

/// Whether `kargo test` on this project will want the JUnit console launcher.
///
/// Read from the resolution's artifact names, which is the same input
/// `kargo test` reads from the lockfile, through the same predicate. The two
/// used to disagree -- one matched the manifest's dev-dependency coordinates
/// and did not know `jupiter` -- so a project whose framework arrived under a
/// name the manifest does not spell would be told by one that the launcher was
/// needed and by the other that it was safe to prune (kargo#227).
fn needs_launcher(result: &ResolutionResult) -> bool {
    crate::ops_test::needs_launcher(result.artifacts.iter().map(|a| a.artifact.as_str()))
}

/// The KSP version annotation processing will provision for, if this project
/// declares a processor at all.
///
/// `resolve_ksp_version` rather than `package.ksp_version`, because that is
/// what the build calls: a project with `[ksp]` processors and no explicit
/// version provisions against its Kotlin version, and the keep set used to
/// miss those jars entirely -- so every fetch deleted what the next build
/// downloaded again.
fn ksp_version(manifest: &Manifest) -> Option<String> {
    if manifest.ksp.is_empty() {
        return None;
    }
    Some(plugins::resolve_ksp_version(manifest))
}

fn is_cached(coord: &Coord, cache: &LocalCache) -> bool {
    let (group, artifact, version) = coord;
    cache.get_jar(group, artifact, version, None).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the fixture parses")
    }

    fn resolved(artifacts: &[&str]) -> ResolutionResult {
        ResolutionResult {
            graph: kargo_resolver::graph::Graph::new(),
            conflicts: kargo_resolver::conflict::Report::default(),
            artifacts: artifacts
                .iter()
                .map(|name| kargo_resolver::resolver::ResolvedArtifact {
                    group: "com.example".into(),
                    artifact: (*name).into(),
                    version: "1.0.0".into(),
                    scope: "test".into(),
                    source: String::new(),
                    checksum: None,
                    dependencies: vec![],
                })
                .collect(),
            version_requests: std::collections::HashMap::new(),
        }
    }

    fn cache() -> (tempfile::TempDir, LocalCache) {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = LocalCache::new(tmp.path());
        (tmp, cache)
    }

    #[test]
    fn a_project_with_no_test_framework_and_no_processor_needs_no_tool_jars() {
        let (_tmp, cache) = cache();

        assert!(
            needed(&manifest(""), &resolved(&["kotlinx-coroutines-core"]), &cache).is_empty(),
            "nothing should be downloaded for a project that can use neither"
        );
    }

    #[test]
    fn the_launcher_is_needed_by_every_spelling_of_a_test_framework() {
        let (_tmp, cache) = cache();

        for name in ["kotlin-test", "kotlin-test-junit5", "junit", "junit-jupiter-api"] {
            let coords = needed(&manifest(""), &resolved(&[name]), &cache);

            assert_eq!(
                coords,
                vec![(
                    JUNIT_PLATFORM_GROUP.to_string(),
                    JUNIT_PLATFORM_STANDALONE.to_string(),
                    JUNIT_PLATFORM_VERSION.to_string(),
                )],
                "`{name}` means the tests run through the JUnit platform, so the launcher \
                 has to be fetchable and un-prunable"
            );
        }
    }

    /// The input is the resolution rather than the manifest, which is what
    /// makes a transitively-acquired framework count. The manifest-reading
    /// predicate this replaced saw nothing here.
    #[test]
    fn a_framework_the_manifest_does_not_spell_still_needs_the_launcher() {
        let (_tmp, cache) = cache();

        assert!(
            !needed(
                &manifest(""),
                &resolved(&["some-wrapper", "junit-jupiter-engine"]),
                &cache
            )
            .is_empty(),
            "the manifest names a wrapper, and the framework arrives underneath it"
        );
    }

    #[test]
    fn a_declared_processor_needs_the_ksp_toolchain() {
        let (_tmp, cache) = cache();
        let m = manifest("[ksp]\nkoin = \"io.insert-koin:koin-ksp-compiler:2.1.0\"\n");

        let coords = needed(&m, &resolved(&[]), &cache);

        assert!(
            !coords.is_empty()
                && coords
                    .iter()
                    .all(|(group, ..)| group.contains("ksp") || group.contains("kotlinx")),
            "the KSP jars are provisioned outside resolution, so they are this list's too: {coords:?}"
        );
    }

    /// The keep set used to read `package.ksp-version` while the build read
    /// `resolve_ksp_version`, so a project with processors and no explicit
    /// version had its KSP jars deleted by every fetch and re-downloaded by
    /// every build.
    #[test]
    fn a_processor_without_an_explicit_ksp_version_falls_back_to_the_kotlin_one() {
        let m = manifest("[ksp]\nkoin = \"io.insert-koin:koin-ksp-compiler:2.1.0\"\n");

        assert_eq!(
            ksp_version(&m).as_deref(),
            Some("2.3.0"),
            "this is the version the build provisions for, so it is the one to keep"
        );
    }

    #[test]
    fn a_ksp_version_without_a_processor_provisions_nothing() {
        let m = manifest("");

        assert!(
            ksp_version(&m).is_none(),
            "annotation processing only runs for a declared processor, so nothing is fetched \
             for a project that declares none"
        );
    }

    #[tokio::test]
    async fn a_project_needing_no_tool_jars_contacts_no_repository() {
        let (_tmp, cache) = cache();
        let m = manifest("");
        let result = resolved(&["kotlinx-serialization-json"]);

        let fetched = provision(&Request {
            manifest: &m,
            result: &result,
            cache: &cache,
            repos: &[],
        })
        .await
        .expect("having nothing to do is not a failure");

        assert_eq!(fetched, 0, "an empty list must not turn into an empty download");
    }
}
