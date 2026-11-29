//! `dirs_path` and its `KARGO_HOME` override.
//!
//! Its own test binary because the tests set process-wide environment
//! variables, and `cargo test` runs the tests in one binary on threads that
//! share them.

use std::path::PathBuf;

use kargo_util::dirs_path;

/// Serialises the tests in this file, since they all mutate the same
/// process-wide environment.
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn kargo_home_is_used_verbatim() {
    let _guard = env_lock();
    std::env::set_var("KARGO_HOME", "/opt/kargo-data");

    let path = dirs_path();

    std::env::remove_var("KARGO_HOME");
    assert_eq!(
        path,
        PathBuf::from("/opt/kargo-data"),
        "the override names the data directory itself, not its parent, so no \
         `.kargo` is appended"
    );
}

#[test]
fn an_empty_kargo_home_falls_back_to_the_home_directory() {
    let _guard = env_lock();
    std::env::set_var("KARGO_HOME", "");

    let path = dirs_path();

    std::env::remove_var("KARGO_HOME");
    assert!(
        path.ends_with(".kargo"),
        "an unset-looking variable must not resolve the data directory to the \
         filesystem root: {}",
        path.display()
    );
}

#[test]
fn without_an_override_the_path_sits_under_the_home_directory() {
    let _guard = env_lock();
    std::env::remove_var("KARGO_HOME");

    let path = dirs_path();

    assert!(
        path.ends_with(".kargo"),
        "the default is `~/.kargo`: {}",
        path.display()
    );
    assert!(
        path.parent().is_some_and(|p| !p.as_os_str().is_empty()),
        "it has to hang off a home directory, not be relative: {}",
        path.display()
    );
}

#[test]
fn the_path_is_absolute_when_the_override_is() {
    let _guard = env_lock();
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    std::env::set_var("KARGO_HOME", tmp.path());

    let path = dirs_path();

    std::env::remove_var("KARGO_HOME");
    assert_eq!(path, tmp.path());
    assert!(path.is_absolute());
}
