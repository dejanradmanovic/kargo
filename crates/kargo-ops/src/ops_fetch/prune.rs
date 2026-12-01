//! Which cached artifacts a fetch is allowed to delete.
//!
//! Pruning keeps the cache from growing without bound, but resolution is not
//! the only thing that puts jars there: `kargo test` provisions a JUnit
//! launcher and annotation processing provisions a KSP toolchain, neither of
//! which appears in any lockfile. Deleting those would make the next build
//! download them again, so they are named here explicitly.
//!
//! None of it applies to a store the machine shares. The keep set is one
//! project's, and a fetch that honoured it there would delete the dependencies
//! of every other checkout -- re-downloading what this crate's own rule says
//! is never re-fetched once verified (kargo#189).

use std::collections::HashSet;

use kargo_core::dependency::Dependency;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_resolver::resolver::ResolutionResult;

/// One cached artifact, as the cache identifies it.
type Coord = (String, String, String);

/// Drop what this resolution no longer needs, and report how many version
/// directories went.
///
/// Nothing is dropped from a machine-wide store, and the keep set is not even
/// computed for one: the artifacts outside it belong to other checkouts.
pub(super) fn stale_artifacts(cache: &LocalCache, manifest: &Manifest, result: &ResolutionResult) -> u32 {
    if cache.is_machine_wide() {
        return 0;
    }
    cache.prune(&keep_set(manifest, result, cache))
}

/// Everything that must survive a prune: the resolution's own artifacts plus
/// whatever is provisioned outside it.
fn keep_set(manifest: &Manifest, result: &ResolutionResult, cache: &LocalCache) -> HashSet<Coord> {
    let mut keep: HashSet<Coord> = result
        .artifacts
        .iter()
        .map(|a| (a.group.clone(), a.artifact.clone(), a.version.clone()))
        .collect();

    if declares_a_test_framework(manifest) {
        keep.insert((
            crate::ops_test::JUNIT_PLATFORM_GROUP.into(),
            crate::ops_test::JUNIT_PLATFORM_STANDALONE.into(),
            crate::ops_test::JUNIT_PLATFORM_VERSION.into(),
        ));
    }

    if let Some(ref ksp_version) = manifest.package.ksp_version {
        keep.extend(kargo_compiler::plugins::auto_provisioned_ksp_jars(ksp_version, cache));
    }

    keep
}

/// Whether the project's dev-dependencies imply `kargo test` will want the
/// JUnit console launcher.
fn declares_a_test_framework(manifest: &Manifest) -> bool {
    manifest.dev_dependencies.values().any(|dep| {
        let coord = match dep {
            Dependency::Short(s) => s.as_str(),
            Dependency::Detailed(d) => d.artifact.as_str(),
            Dependency::Catalog(c) => c.catalog.as_str(),
        };
        coord.contains("kotlin-test") || coord.contains("junit")
    })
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

    /// A resolution that needs nothing, so a prune that runs deletes whatever
    /// it is pointed at.
    fn resolves_to_nothing() -> ResolutionResult {
        ResolutionResult {
            graph: kargo_resolver::graph::Graph::new(),
            conflicts: kargo_resolver::conflict::Report::default(),
            artifacts: Vec::new(),
            version_requests: std::collections::HashMap::new(),
        }
    }

    /// Put a jar in a cache's own store, the way a fetch would have.
    fn store_a_jar(cache: &LocalCache) {
        cache
            .put_jar("io.ktor", "ktor-server-netty-jvm", "3.6.2", None, b"netty")
            .expect("the cache is writable");
    }

    /// kargo#189: the keep set is this project's, and on a store every
    /// checkout shares, everything outside it is another project's dependency
    /// graph. A fetch in one checkout used to empty the store for all of them.
    ///
    /// Asserted through `is_machine_wide` rather than by relocating
    /// `KARGO_HOME`: the variable belongs to the process, and the rest of this
    /// binary's tests read it. That a machine-wide prune deletes nothing is
    /// pinned where a store can be relocated safely, in `cache_sharing.rs`.
    #[test]
    fn a_machine_wide_store_is_never_pruned_by_a_fetch() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let shared = LocalCache::shared(tmp.path());

        assert!(shared.is_machine_wide(), "LocalCache::shared is the machine-wide one");
        assert_eq!(
            stale_artifacts(&shared, &manifest(""), &resolves_to_nothing()),
            0,
            "a fetch may not delete from a store the other checkouts are reading"
        );
    }

    /// The other half: a cache that owns its store still gets thinned out, so
    /// the guard above is a guard and not the end of pruning.
    #[test]
    fn a_cache_that_owns_its_store_still_prunes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let own = LocalCache::new(tmp.path());
        store_a_jar(&own);

        assert_eq!(
            stale_artifacts(&own, &manifest(""), &resolves_to_nothing()),
            1,
            "the one version directory nothing resolves to goes"
        );
    }

    /// kargo#225: the keep set comes from the resolution, which is walked
    /// whole whatever `--skip-dev` or `--dev-only` narrowed the downloads to.
    /// Deriving it from what was fetched instead would have a `--skip-dev` run
    /// delete the test jars an earlier `--dev-only` run put there.
    #[test]
    fn the_keep_set_holds_the_dev_scope_whichever_mode_fetched() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let own = LocalCache::new(tmp.path());
        let mut resolved = resolves_to_nothing();
        resolved.artifacts.push(kargo_resolver::resolver::ResolvedArtifact {
            group: "io.ktor".into(),
            artifact: "ktor-server-netty-jvm".into(),
            version: "3.6.2".into(),
            scope: crate::ops_fetch::DEV_SCOPE.into(),
            source: String::new(),
            checksum: None,
            dependencies: vec![],
        });
        store_a_jar(&own);

        assert_eq!(
            stale_artifacts(&own, &manifest(""), &resolved),
            0,
            "a dev-dependency the resolution names is kept, cached or not"
        );
    }

    #[test]
    fn a_project_without_a_test_framework_declares_none() {
        assert!(!declares_a_test_framework(&manifest("")));
    }

    #[test]
    fn a_short_kotlin_test_dependency_declares_one() {
        let m = manifest("[dev-dependencies]\nkotlin-test = \"org.jetbrains.kotlin:kotlin-test:2.3.0\"\n");

        assert!(
            declares_a_test_framework(&m),
            "the launcher must survive pruning for a project that will ask for it"
        );
    }

    #[test]
    fn a_junit_dependency_declares_one() {
        let m = manifest("[dev-dependencies]\njupiter = \"org.junit.jupiter:junit-jupiter:5.10.0\"\n");

        assert!(declares_a_test_framework(&m));
    }

    #[test]
    fn an_unrelated_dev_dependency_declares_none() {
        let m = manifest("[dev-dependencies]\nmockk = \"io.mockk:mockk:1.13.0\"\n");

        assert!(
            !declares_a_test_framework(&m),
            "nothing should be kept for a project that cannot use the launcher"
        );
    }
}
