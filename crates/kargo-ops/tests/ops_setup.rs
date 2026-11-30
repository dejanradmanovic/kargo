//! The `ops_setup` entry points, through the surface `kargo-ops` publishes.
//!
//! The decisions behind them -- whether a manifest declares anything to
//! resolve, whether a lockfile is stale, which JDK satisfies a target -- are
//! private to `lockfile` and `preflight` and are tested where they live. What
//! is left for this tier is the three public entry points and the branches
//! they take when a project is missing or has nothing to set up.

use std::path::PathBuf;

use kargo_ops::ops_setup::{ensure_lockfile, post_scaffold, print_preflight_summary, PreflightResult};
use kargo_toolchain::discovery::ToolchainPaths;
use kargo_toolchain::sdk;

const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n";

/// A JVM-only result, which every summary case below varies from.
fn preflight_result() -> PreflightResult {
    PreflightResult {
        toolchain: ToolchainPaths {
            home: PathBuf::from("/kotlin/2.3.0"),
            version: "2.3.0".parse().expect("a literal Kotlin version parses"),
            kotlinc: PathBuf::from("/kotlin/2.3.0/bin/kotlinc"),
            kotlin_native: None,
        },
        jdk: sdk::JdkInfo {
            home: PathBuf::from("/jdk/21"),
            version: "21".to_string(),
        },
        java_target: "21".to_string(),
        android_sdk: None,
        xcode: None,
    }
}

#[tokio::test]
async fn ensure_lockfile_does_nothing_for_a_project_with_no_dependencies() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    std::fs::write(tmp.path().join("Kargo.toml"), MANIFEST).expect("the temp dir is writable");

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

#[tokio::test]
async fn post_scaffold_returns_early_without_a_manifest() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    // Best-effort by design: scaffolding has already happened by the time
    // this runs, so a missing manifest is a no-op rather than a failure.
    post_scaffold(tmp.path()).await;
}

#[test]
fn print_preflight_summary_handles_a_jvm_only_result() {
    // `ui::note` writes to stderr, so this asserts only that every branch
    // formats without panicking.
    print_preflight_summary(&preflight_result());
}

#[test]
fn print_preflight_summary_handles_android_and_xcode() {
    print_preflight_summary(&PreflightResult {
        android_sdk: Some(sdk::AndroidSdkInfo {
            home: PathBuf::from("/android-sdk"),
            has_cmdline_tools: true,
            installed_platforms: vec![34, 35],
            installed_build_tools: vec!["35.0.0".to_string()],
        }),
        xcode: Some(sdk::XcodeInfo {
            sdk_path: PathBuf::from("/Applications/Xcode.app"),
            version: None,
        }),
        ..preflight_result()
    });
}

#[test]
fn print_preflight_summary_handles_an_android_sdk_with_no_platforms() {
    print_preflight_summary(&PreflightResult {
        android_sdk: Some(sdk::AndroidSdkInfo {
            home: PathBuf::from("/android-sdk"),
            has_cmdline_tools: false,
            installed_platforms: vec![],
            installed_build_tools: vec![],
        }),
        ..preflight_result()
    });
}
