//! Keeping `Kargo.lock` in step with the manifest, and trusting the cache.

use std::path::Path;

use kargo_core::lockfile::{LockedPackage, Lockfile};
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_util::errors::KargoError;

/// Ensure the lockfile is present and current before a build reads it.
///
/// Resolves again when it is missing, unreadable, out of step with the
/// manifest, or names JARs the cache does not have. Then verifies the cached
/// JARs against the checksums it records, which is what catches a corrupted
/// or tampered-with cache.
pub async fn ensure_lockfile(project_dir: &Path) -> miette::Result<()> {
    let manifest = Manifest::from_path(&project_dir.join("Kargo.toml"))?;
    if declares_no_dependencies(&manifest) {
        return Ok(());
    }

    let lockfile_path = project_dir.join("Kargo.lock");
    if needs_resolve(project_dir, &manifest, &lockfile_path) {
        crate::ops_fetch::fetch(project_dir, false).await?;
    }

    // A lockfile that still will not read is the resolver's problem to
    // report, not this check's.
    if let Ok(lockfile) = Lockfile::from_path(&lockfile_path) {
        verify_cached_checksums(project_dir, &lockfile)?;
    }
    Ok(())
}

/// Whether there is anything a lockfile would record.
fn declares_no_dependencies(manifest: &Manifest) -> bool {
    manifest.dependencies.is_empty()
        && manifest.dev_dependencies.is_empty()
        && manifest.ksp.is_empty()
        && manifest.kapt.is_empty()
}

/// Whether the lockfile has to be rebuilt before a build can act on it.
fn needs_resolve(project_dir: &Path, manifest: &Manifest, lockfile_path: &Path) -> bool {
    let Ok(lockfile) = Lockfile::from_path(lockfile_path) else {
        return true;
    };

    let declared = crate::ops_fetch::collect_declared_deps(manifest);
    if !lockfile.is_up_to_date(&declared) {
        return true;
    }

    // An accurate lockfile is still not enough: the build compiles against
    // the JARs themselves, so one missing from the cache means resolving
    // again to fetch it.
    let cache = LocalCache::new(project_dir);
    lockfile.package.iter().any(|pkg| is_missing_from_cache(pkg, &cache))
}

/// Whether a locked package's JAR is absent from the cache.
///
/// Processor scopes are exempt: a KSP or KAPT JAR is fetched by the pass that
/// needs it, so its absence says nothing about the lockfile.
fn is_missing_from_cache(pkg: &LockedPackage, cache: &LocalCache) -> bool {
    let scope = pkg.scope.as_deref().unwrap_or("compile");
    if scope == "ksp" || scope == "kapt" {
        return false;
    }

    cache.get_jar(&pkg.group, &pkg.name, &pkg.version, None).is_none()
}

/// Verify that cached JARs match the checksums recorded in `Kargo.lock`.
///
/// Skips entries without a recorded checksum or without a cached JAR.
fn verify_cached_checksums(project_dir: &Path, lockfile: &kargo_core::lockfile::Lockfile) -> miette::Result<()> {
    let cache = kargo_maven::cache::LocalCache::new(project_dir);

    let mut tasks: Vec<(String, std::path::PathBuf, String)> = Vec::new();

    for pkg in &lockfile.package {
        let expected = match &pkg.checksum {
            Some(c) if !c.is_empty() => c.clone(),
            _ => continue,
        };

        let jar_path = match cache.get_jar(&pkg.group, &pkg.name, &pkg.version, None) {
            Some(p) => p,
            None => continue,
        };

        let key = format!("{}:{}:{}", pkg.group, pkg.name, pkg.version);
        tasks.push((key, jar_path, expected));
    }

    // Hash JARs in parallel using thread scope with streaming hashing
    let results: Vec<miette::Result<()>> = std::thread::scope(|s| {
        let handles: Vec<_> = tasks
            .iter()
            .map(|(key, jar_path, expected)| {
                let key = key.clone();
                let jar_path = jar_path.clone();
                let expected = expected.clone();
                s.spawn(move || -> miette::Result<()> {
                    let actual = kargo_util::hash::sha256_file_streaming(&jar_path).map_err(|e| KargoError::Fs {
                        message: format!("Failed to read cached JAR {key}: {e}"),
                    })?;
                    if actual != expected {
                        return Err(KargoError::Checksum {
                            message: format!(
                                "Checksum mismatch for {key}\n  \
                                 expected: {expected}\n  \
                                 actual:   {actual}",
                            ),
                        }
                        .into());
                    }
                    Ok(())
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });

    for result in results {
        result?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n";
    const JAR_BYTES: &[u8] = b"jar!";
    /// A well-formed digest that is deliberately not the one of `JAR_BYTES`.
    const WRONG_SHA256: &str = "8c25c1bf85d4c0d9c0ea0b1a1c60fcca0b7cdbd9ea4f2b0bf1e7eb0ee2d4b40a";

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, bytes).expect("the temp file is writable");
    }

    fn cache_jar(project: &Path, group: &str, name: &str, version: &str) -> String {
        let jar = project
            .join(".kargo")
            .join("dependencies")
            .join(group.replace('.', "/"))
            .join(name)
            .join(version)
            .join(format!("{name}-{version}.jar"));
        write(&jar, JAR_BYTES);
        kargo_util::hash::sha256_file_streaming(&jar).expect("the cached JAR is readable")
    }

    fn locked(name: &str, checksum: Option<&str>) -> LockedPackage {
        LockedPackage {
            name: name.into(),
            group: "com.example".into(),
            version: "1.0.0".into(),
            checksum: checksum.map(str::to_string),
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }
    }

    #[test]
    fn verify_cached_checksums_accepts_a_jar_that_matches() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let digest = cache_jar(tmp.path(), "com.example", "lib", "1.0.0");
        let lockfile = Lockfile {
            package: vec![locked("lib", Some(&digest))],
        };

        verify_cached_checksums(tmp.path(), &lockfile).expect("a JAR whose digest matches the lockfile verifies");
    }

    #[test]
    fn verify_cached_checksums_rejects_a_jar_that_does_not() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        cache_jar(tmp.path(), "com.example", "lib", "1.0.0");
        let lockfile = Lockfile {
            package: vec![locked("lib", Some(WRONG_SHA256))],
        };

        let err = verify_cached_checksums(tmp.path(), &lockfile)
            .expect_err("a cached JAR that disagrees with the lockfile must not build");
        let msg = err.to_string();

        assert!(
            msg.contains("com.example:lib:1.0.0") && msg.contains(WRONG_SHA256),
            "the message names the artifact and the expected digest: {msg}"
        );
    }

    #[test]
    fn verify_cached_checksums_skips_entries_with_nothing_to_compare() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        cache_jar(tmp.path(), "com.example", "no-checksum", "1.0.0");
        let lockfile = Lockfile {
            package: vec![
                locked("no-checksum", None),
                locked("blank-checksum", Some("")),
                locked("not-cached", Some(WRONG_SHA256)),
            ],
        };

        verify_cached_checksums(tmp.path(), &lockfile)
            .expect("an entry with no checksum or no cached JAR has nothing to disagree with");
    }

    #[tokio::test]
    async fn ensure_lockfile_does_nothing_for_a_project_with_no_dependencies() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("Kargo.toml"), MANIFEST.as_bytes());

        ensure_lockfile(tmp.path())
            .await
            .expect("there is nothing to resolve, so no network is touched");

        assert!(
            !tmp.path().join("Kargo.lock").exists(),
            "a project with no dependencies needs no lockfile"
        );
    }

    #[tokio::test]
    async fn ensure_lockfile_without_a_manifest_is_an_error() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            ensure_lockfile(tmp.path()).await.is_err(),
            "there is no manifest to read dependencies from"
        );
    }

    #[test]
    fn a_manifest_declaring_nothing_needs_no_lockfile() {
        let manifest = Manifest::parse_toml(MANIFEST).expect("the fixture manifest is valid TOML");

        assert!(
            declares_no_dependencies(&manifest),
            "with no dependencies in any section there is nothing for a lockfile to record"
        );
    }

    #[test]
    fn a_processor_dependency_is_enough_to_need_a_lockfile() {
        let manifest = Manifest::parse_toml(&format!(
            "{MANIFEST}[ksp]\nroom = \"androidx.room:room-compiler:2.6.1\"\n"
        ))
        .expect("the fixture manifest is valid TOML");

        assert!(
            !declares_no_dependencies(&manifest),
            "a KSP processor is resolved and locked like any other dependency"
        );
    }

    #[test]
    fn a_missing_lockfile_has_to_be_resolved() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let manifest = Manifest::parse_toml(MANIFEST).expect("the fixture manifest is valid TOML");

        assert!(
            needs_resolve(tmp.path(), &manifest, &tmp.path().join("Kargo.lock")),
            "there is nothing to read, so the build cannot trust anything yet"
        );
    }

    #[test]
    fn a_lockfile_that_will_not_parse_has_to_be_resolved() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let lockfile_path = tmp.path().join("Kargo.lock");
        write(&lockfile_path, b"this is not TOML [[[");
        let manifest = Manifest::parse_toml(MANIFEST).expect("the fixture manifest is valid TOML");

        assert!(
            needs_resolve(tmp.path(), &manifest, &lockfile_path),
            "an unreadable lockfile is no better than a missing one"
        );
    }

    #[test]
    fn a_locked_jar_missing_from_the_cache_has_to_be_resolved() {
        let cache = LocalCache::new(Path::new("nowhere"));

        assert!(
            is_missing_from_cache(&locked("lib", None), &cache),
            "the build compiles against the JAR itself, so an accurate lockfile is not enough"
        );
    }

    #[test]
    fn a_processor_jar_missing_from_the_cache_is_not_a_stale_lockfile() {
        let cache = LocalCache::new(Path::new("nowhere"));
        let mut processor = locked("room-compiler", None);
        processor.scope = Some("ksp".to_string());

        assert!(
            !is_missing_from_cache(&processor, &cache),
            "a KSP JAR is fetched by the pass that needs it, so its absence says nothing"
        );
    }
}
