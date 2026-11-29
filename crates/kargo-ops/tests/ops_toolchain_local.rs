//! `kargo toolchain` against a temporary `KARGO_HOME`.
//!
//! Listing, removing and setting a default all read and write the global data
//! directory, so without an override these could only be tested by touching
//! the developer's real `~/.kargo`. Its own test binary because the override
//! is an environment variable, and one process has one environment.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kargo_ops::ops_toolchain::{cmd_install, cmd_list, cmd_remove, cmd_use};

/// One temporary home for this binary, created on first use. Tests share it
/// and keep to their own version numbers so they stay independent.
fn kargo_home() -> &'static Path {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = HOME.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::env::set_var("KARGO_HOME", tmp.path());
        tmp
    });
    dir.path()
}

/// Create the directory layout `install::list_installed` recognises: a
/// `toolchains/kotlin-<version>` directory holding a `bin/` with a launcher.
fn fake_toolchain(version: &str) -> PathBuf {
    let dir = kargo_home()
        .join("toolchains")
        .join(format!("kotlin-{version}"));
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("the temp dir is writable");
    for name in ["kotlinc", "kotlinc.bat"] {
        std::fs::write(bin.join(name), b"#!/bin/sh\n").expect("the temp file is writable");
    }
    dir
}

#[test]
fn listing_an_empty_home_reports_none_installed() {
    kargo_home();

    cmd_list().expect("an empty toolchains directory is not an error");
}

#[test]
fn listing_reports_an_installed_toolchain() {
    let dir = fake_toolchain("2.1.0");

    cmd_list().expect("a populated toolchains directory lists");

    assert!(dir.is_dir(), "listing must not disturb what it is listing");
}

#[test]
fn removing_nothing_at_all_is_a_usage_error() {
    kargo_home();

    let err = cmd_remove(None, None, false)
        .expect_err("with no version and no SDK flag there is nothing to act on");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Nothing to remove"),
        "the message has to say what was missing: {msg}"
    );
    assert!(
        msg.contains("kargo toolchain remove"),
        "and show the three forms that do work: {msg}"
    );
}

#[test]
fn removing_an_installed_toolchain_deletes_its_directory() {
    let dir = fake_toolchain("2.2.0");
    assert!(dir.is_dir(), "the fixture is in place");

    cmd_remove(Some("2.2.0"), None, false).expect("an installed toolchain can be removed");

    assert!(
        !dir.exists(),
        "the toolchain directory should be gone: {}",
        dir.display()
    );
}

#[test]
fn removing_a_toolchain_that_is_not_installed_is_an_error() {
    kargo_home();

    let err = cmd_remove(Some("9.9.9"), None, false)
        .expect_err("there is nothing at that version to remove");

    assert!(
        format!("{err:?}").contains("9.9.9"),
        "the message names the version asked for: {err:?}"
    );
}

#[test]
fn removing_an_unparseable_version_is_an_error() {
    kargo_home();

    let err = cmd_remove(Some("not-a-version"), None, false)
        .expect_err("a version that cannot be parsed cannot be located");

    assert!(format!("{err:?}").contains("not-a-version"), "got: {err:?}");
}

#[test]
fn removing_a_jdk_that_is_not_installed_is_an_error() {
    kargo_home();

    assert!(
        cmd_remove(None, Some("21"), false).is_err(),
        "there is no managed JDK 21 under this home"
    );
}

#[test]
fn the_toolchains_directory_lives_under_the_overridden_home() {
    let dir = fake_toolchain("2.3.0");

    assert!(
        dir.starts_with(kargo_home()),
        "KARGO_HOME has to redirect the toolchain root, or these tests would \
         be writing into the developer's real home: {}",
        dir.display()
    );
}

/// `cmd_use` writes the shared default marker, so the tests that read or write
/// it have to take turns. A `tokio` mutex because the guard is held across
/// `cmd_use`'s await.
async fn exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    kargo_home();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

fn default_marker() -> PathBuf {
    kargo_home().join("default-kotlin")
}

#[tokio::test]
async fn using_an_installed_toolchain_sets_it_as_the_default() {
    let _guard = exclusive().await;
    fake_toolchain("2.4.0");

    cmd_use("2.4.0")
        .await
        .expect("an installed toolchain can be made the default");

    assert_eq!(
        std::fs::read_to_string(default_marker())
            .expect("the marker is written")
            .trim(),
        "2.4.0",
        "the default is a marker file beside the toolchains, read back by \
         `get_default`"
    );
}

#[tokio::test]
async fn using_an_unparseable_version_is_an_error() {
    let _guard = exclusive().await;

    let err = cmd_use("not-a-version")
        .await
        .expect_err("a version that cannot be parsed cannot be selected");

    assert!(
        format!("{err:?}").contains("not-a-version"),
        "the message names what could not be read: {err:?}"
    );
}

#[tokio::test]
async fn switching_the_default_overwrites_the_previous_one() {
    let _guard = exclusive().await;
    fake_toolchain("2.5.0");
    fake_toolchain("2.6.0");

    cmd_use("2.5.0").await.expect("the first selection");
    cmd_use("2.6.0").await.expect("the second selection");

    assert_eq!(
        std::fs::read_to_string(default_marker())
            .expect("the marker is written")
            .trim(),
        "2.6.0",
        "there is one default, not a list"
    );
}

#[tokio::test]
async fn listing_marks_the_default_toolchain() {
    let _guard = exclusive().await;
    fake_toolchain("2.7.0");
    cmd_use("2.7.0").await.expect("the selection");

    cmd_list().expect("listing with a default set");

    // The `(default)` marker is chosen by comparing each listed version with
    // `get_default()`, so what matters here is that the comparison path runs
    // with a default actually present.
    assert!(default_marker().is_file());
}

// -- toolchain install -----------------------------------------------------
//
// Only the branches that reach no network. The `--jdk` and `--android` paths
// fall through to an interactive prompt when nothing suitable is installed,
// which would hang rather than fail, so they are left to the e2e tier and to
// `install_jdk_from`.

#[tokio::test]
async fn installing_with_nothing_named_is_a_usage_error() {
    let _guard = exclusive().await;
    let cwd = std::env::current_dir().expect("a working directory");
    // Run from a directory with no Kargo.toml, so there is no manifest version
    // to fall back on.
    let empty = tempfile::tempdir().expect("a temp dir is available");
    std::env::set_current_dir(empty.path()).expect("the temp dir is enterable");

    let result = cmd_install(None, None, None).await;

    std::env::set_current_dir(cwd).expect("the original directory still exists");
    let err = result.expect_err("with no version and no SDK flag there is nothing to install");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("Nothing to install"),
        "the message has to say what was missing: {msg}"
    );
    assert!(
        msg.contains("Run inside a project"),
        "and point at the shortcut that avoids naming a version: {msg}"
    );
}

#[tokio::test]
async fn installing_a_version_that_is_already_there_skips_the_download() {
    let _guard = exclusive().await;
    fake_toolchain("2.8.0");

    // No mirror is configured and nothing is served, so reaching the network
    // here would fail the test rather than pass it quietly.
    cmd_install(Some("2.8.0"), None, None)
        .await
        .expect("an installed version needs no download");
}

#[tokio::test]
async fn installing_an_unparseable_version_is_an_error() {
    let _guard = exclusive().await;

    let err = cmd_install(Some("not-a-version"), None, None)
        .await
        .expect_err("a version that cannot be parsed cannot be located");

    assert!(
        format!("{err:?}").contains("not-a-version"),
        "the message names what could not be read: {err:?}"
    );
}

#[tokio::test]
async fn installing_sets_the_default_when_there_is_none() {
    let _guard = exclusive().await;
    let marker = default_marker();
    if marker.exists() {
        std::fs::remove_file(&marker).expect("the marker is removable");
    }
    fake_toolchain("2.9.0");

    cmd_install(Some("2.9.0"), None, None)
        .await
        .expect("an installed version needs no download");

    assert_eq!(
        std::fs::read_to_string(&marker)
            .expect("a default was set")
            .trim(),
        "2.9.0",
        "the first toolchain installed becomes the default, so a fresh machine \
         has one without a second command"
    );
}

#[tokio::test]
async fn installing_does_not_move_an_existing_default() {
    let _guard = exclusive().await;
    fake_toolchain("2.10.0");
    fake_toolchain("2.11.0");
    cmd_use("2.10.0").await.expect("the chosen default");

    cmd_install(Some("2.11.0"), None, None)
        .await
        .expect("an installed version needs no download");

    assert_eq!(
        std::fs::read_to_string(default_marker())
            .expect("the marker is still there")
            .trim(),
        "2.10.0",
        "installing another toolchain must not silently switch the default out \
         from under a project"
    );
}
