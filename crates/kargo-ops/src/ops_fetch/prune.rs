//! Which cached artifacts a fetch is allowed to delete.
//!
//! Pruning keeps the cache from growing without bound, but resolution is not
//! the only thing that puts jars there: `kargo test` provisions a JUnit
//! launcher and annotation processing provisions a KSP toolchain, neither of
//! which appears in any lockfile. Deleting those would make the next build
//! download them again, so they are named here explicitly.

use std::collections::HashSet;

use kargo_core::dependency::Dependency;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_resolver::resolver::ResolutionResult;

/// One cached artifact, as the cache identifies it.
type Coord = (String, String, String);

/// Everything that must survive a prune: the resolution's own artifacts plus
/// whatever is provisioned outside it.
pub(super) fn keep_set(manifest: &Manifest, result: &ResolutionResult, cache: &LocalCache) -> HashSet<Coord> {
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
