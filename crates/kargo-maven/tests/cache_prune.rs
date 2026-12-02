//! Pruning the local artifact cache.
//!
//! `prune` walks the Maven layout, works out each coordinate from the path,
//! and deletes what the resolved set no longer needs. Deleting the wrong
//! directory costs a re-download at best and removes a POM the resolver still
//! needs at worst, so the rules are worth pinning:
//!
//! - a directory with a JAR and no longer in the keep set goes;
//! - a POM-only directory stays, because the resolver caches POMs for
//!   versions that lost "nearest wins";
//! - directories left empty by a prune are tidied up.

use std::collections::HashSet;
use std::path::Path;

use kargo_maven::cache::LocalCache;

fn coord(group: &str, artifact: &str, version: &str) -> (String, String, String) {
    (group.to_string(), artifact.to_string(), version.to_string())
}

/// Write a file into the cache at the Maven layout for a coordinate.
fn cache_file(cache: &LocalCache, group: &str, artifact: &str, version: &str, file: &str) {
    let dir = cache.artifact_dir(group, artifact, version);
    std::fs::create_dir_all(&dir).expect("the temp dir is writable");
    std::fs::write(dir.join(file), [7u8; 512]).expect("the temp file is writable");
}

fn artifact_dir(cache: &LocalCache, group: &str, artifact: &str, version: &str) -> std::path::PathBuf {
    cache.artifact_dir(group, artifact, version)
}

fn cache_in(root: &Path) -> LocalCache {
    LocalCache::from_root(root.to_path_buf())
}

#[test]
fn a_jar_no_longer_resolved_is_pruned() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "com.example", "stale", "1.0.0", "stale-1.0.0.jar");

    let removed = cache.prune(&HashSet::new());

    assert_eq!(removed, 1, "the one unreferenced artifact should be removed");
    assert!(
        !artifact_dir(&cache, "com.example", "stale", "1.0.0").exists(),
        "its version directory should be gone"
    );
}

#[test]
fn a_jar_still_resolved_is_kept() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "com.example", "kept", "1.0.0", "kept-1.0.0.jar");

    let keep = HashSet::from([coord("com.example", "kept", "1.0.0")]);
    let removed = cache.prune(&keep);

    assert_eq!(removed, 0);
    assert!(
        artifact_dir(&cache, "com.example", "kept", "1.0.0").is_dir(),
        "pruning must not delete what the lockfile still points at"
    );
}

#[test]
fn only_the_unresolved_version_of_an_artifact_is_pruned() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "com.example", "lib", "1.0.0", "lib-1.0.0.jar");
    cache_file(&cache, "com.example", "lib", "2.0.0", "lib-2.0.0.jar");

    let keep = HashSet::from([coord("com.example", "lib", "2.0.0")]);
    let removed = cache.prune(&keep);

    assert_eq!(removed, 1);
    assert!(!artifact_dir(&cache, "com.example", "lib", "1.0.0").exists());
    assert!(
        artifact_dir(&cache, "com.example", "lib", "2.0.0").is_dir(),
        "two versions of one artifact are independent entries"
    );
}

#[test]
fn a_pom_only_directory_survives_a_prune() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "com.example", "loser", "1.0.0", "loser-1.0.0.pom");

    let removed = cache.prune(&HashSet::new());

    assert_eq!(removed, 0, "a POM is not an artifact to reclaim");
    assert!(
        artifact_dir(&cache, "com.example", "loser", "1.0.0").is_dir(),
        "the resolver caches POMs for versions that lost nearest-wins, and \
         deleting them forces a re-download on the next resolve"
    );
}

/// An Android library publishes an `.aar` and no jar, so a prune that counted
/// only jars would read its version directory as POM-only and keep it for
/// ever.
#[test]
fn an_aar_no_longer_resolved_is_pruned_like_a_jar() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(
        &cache,
        "androidx.appcompat",
        "appcompat",
        "1.7.0",
        "appcompat-1.7.0.aar",
    );

    let removed = cache.prune(&HashSet::new());

    assert_eq!(removed, 1, "the archive is an artifact to reclaim");
    assert!(
        !artifact_dir(&cache, "androidx.appcompat", "appcompat", "1.7.0").is_dir(),
        "and the expansion beside it goes with it, since both live in the version directory"
    );
}

#[test]
fn an_aar_the_resolution_still_needs_is_kept() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(
        &cache,
        "androidx.appcompat",
        "appcompat",
        "1.7.0",
        "appcompat-1.7.0.aar",
    );

    let keep = HashSet::from([coord("androidx.appcompat", "appcompat", "1.7.0")]);

    assert_eq!(cache.prune(&keep), 0, "the keep set covers it");
    assert!(artifact_dir(&cache, "androidx.appcompat", "appcompat", "1.7.0").is_dir());
}

#[test]
fn a_deep_group_path_is_reconstructed_correctly() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(
        &cache,
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core",
        "1.8.0",
        "kotlinx-coroutines-core-1.8.0.jar",
    );

    // The group has three dot-separated parts, so the coordinate has to be
    // rebuilt from four path components rather than assuming a fixed depth.
    let keep = HashSet::from([coord("org.jetbrains.kotlinx", "kotlinx-coroutines-core", "1.8.0")]);

    assert_eq!(
        cache.prune(&keep),
        0,
        "a multi-level group must still match the keep set"
    );
    assert_eq!(
        cache.prune(&HashSet::new()),
        1,
        "and must be prunable when it is not in it"
    );
}

#[test]
fn directories_left_empty_by_a_prune_are_removed() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "com.example", "only", "1.0.0", "only-1.0.0.jar");

    cache.prune(&HashSet::new());

    assert!(
        !tmp.path().join("com").exists(),
        "the group directories above a pruned artifact have nothing left in \
         them, and leaving them behind accumulates forever"
    );
}

#[test]
fn pruning_an_empty_cache_removes_nothing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert_eq!(cache_in(tmp.path()).prune(&HashSet::new()), 0);
}

#[test]
fn pruning_a_cache_that_does_not_exist_removes_nothing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(&tmp.path().join("never-created"));

    assert_eq!(
        cache.prune(&HashSet::new()),
        0,
        "a project that has never fetched has nothing to prune, and that is \
         not an error"
    );
}

#[test]
fn the_reported_size_grows_with_what_is_cached() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());

    let empty = cache.size();
    cache_file(&cache, "com.example", "lib", "1.0.0", "lib-1.0.0.jar");

    assert!(
        cache.size() > empty,
        "`kargo cache stats` reports this number, so it has to track contents"
    );
}

#[test]
fn a_stray_file_in_the_cache_root_is_left_alone() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache_file(&cache, "org.example", "lib", "1.0.0", "lib-1.0.0.jar");
    let stray = tmp.path().join(".cache-lock");
    std::fs::write(&stray, "held").expect("the temp file is writable");

    let removed = cache.prune(&HashSet::new());

    assert_eq!(removed, 1, "only the artifact directory is a prune candidate");
    assert!(
        stray.is_file(),
        "a file beside the group directories is not an artifact, and the walk has to step over it"
    );
}

#[test]
fn a_directory_too_shallow_to_be_a_coordinate_is_left_alone() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    // `<root>/orphan/stray.jar` is two components, where a coordinate needs at
    // least three: group, artifact, version.
    let orphan = tmp.path().join("orphan");
    std::fs::create_dir_all(&orphan).expect("the temp dir is writable");
    std::fs::write(orphan.join("stray.jar"), [7u8; 512]).expect("the temp file is writable");

    let removed = cache.prune(&HashSet::new());

    assert_eq!(
        removed, 0,
        "nothing in the cache resolves to a coordinate, so nothing is pruned"
    );
    assert!(
        orphan.join("stray.jar").is_file(),
        "a JAR whose path names no coordinate must survive: deleting it would be guesswork"
    );
}
