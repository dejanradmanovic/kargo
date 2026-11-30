//! `kargo self info` and `kargo self clean` against a temporary `KARGO_HOME`.
//!
//! Both read and write the global data directory, so without the override they
//! could only be tested against the developer's real `~/.kargo` -- and `clean`
//! would have deleted their caches to do it.
//!
//! `kargo self update` is not here: it queries the GitHub releases API, and
//! pointing it elsewhere is what `check_for_update_from` is for. Those tests
//! live in `ops_self_update_release.rs`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kargo_ops::ops_self::{cmd_clean, cmd_info};

/// One temporary `KARGO_HOME` for this binary, set before anything reads it.
fn kargo_home() -> &'static Path {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::env::set_var("KARGO_HOME", tmp.path());
        tmp
    })
    .path()
}

/// `cmd_clean` removes directories `cmd_info` reports on, so the tests here
/// take turns rather than deleting each other's fixtures.
fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    kargo_home();
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the temp dir is writable");
    }
    std::fs::write(path, bytes).expect("the temp file is writable");
}

/// Populate the two directories `self clean` reclaims.
fn populate_caches() -> (PathBuf, PathBuf) {
    let cache = kargo_home().join("cache");
    let build_cache = kargo_home().join("build-cache");
    write_file(
        &cache.join("com").join("example").join("lib.jar"),
        &[7u8; 4096],
    );
    write_file(&build_cache.join("abc123").join("output.bin"), &[7u8; 2048]);
    (cache, build_cache)
}

fn remove_caches() {
    for dir in ["cache", "build-cache"] {
        let path = kargo_home().join(dir);
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("the temp dir is removable");
        }
    }
}

// -- self clean ------------------------------------------------------------

#[test]
fn cleaning_removes_both_global_caches() {
    let _guard = exclusive();
    let (cache, build_cache) = populate_caches();

    cmd_clean().expect("both directories are removable");

    assert!(
        !cache.exists(),
        "the dependency cache should be gone: {}",
        cache.display()
    );
    assert!(
        !build_cache.exists(),
        "and so should the build cache: {}",
        build_cache.display()
    );
}

#[test]
fn cleaning_an_already_clean_home_succeeds() {
    let _guard = exclusive();
    remove_caches();

    cmd_clean().expect("nothing to clean is not an error");
}

#[test]
fn cleaning_is_idempotent() {
    let _guard = exclusive();
    populate_caches();

    cmd_clean().expect("the first clean");
    cmd_clean().expect("the second clean has nothing left to do");
}

#[test]
fn cleaning_leaves_the_toolchains_alone() {
    let _guard = exclusive();
    populate_caches();
    let toolchain = kargo_home().join("toolchains").join("kotlin-2.3.0");
    write_file(&toolchain.join("bin").join("kotlinc"), b"#!/bin/sh\n");

    cmd_clean().expect("the clean succeeds");

    assert!(
        toolchain.is_dir(),
        "`self clean` reclaims caches; re-downloading a compiler is not a cache miss"
    );
}

// -- self info -------------------------------------------------------------

#[test]
fn info_reports_on_an_empty_home() {
    let _guard = exclusive();
    remove_caches();

    cmd_info("0.3.0").expect("an empty home is still reportable");
}

#[test]
fn info_reports_an_installed_toolchain_and_the_default() {
    let _guard = exclusive();
    let toolchain = kargo_home().join("toolchains").join("kotlin-2.3.0");
    write_file(&toolchain.join("bin").join("kotlinc"), b"#!/bin/sh\n");
    write_file(&kargo_home().join("default-kotlin"), b"2.3.0\n");

    cmd_info("0.3.0").expect("a populated home is reportable");

    assert!(
        toolchain.is_dir(),
        "reporting must not disturb what it reports on"
    );
}

#[test]
fn info_reports_the_cache_size() {
    let _guard = exclusive();
    populate_caches();

    cmd_info("0.3.0").expect("the cache size is read, not computed from a config");
}
