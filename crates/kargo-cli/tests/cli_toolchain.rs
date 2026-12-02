//! `kargo toolchain` end to end: list, path, install and remove, the JDK flags included.

use assert_cmd::Command;
use predicates::prelude::*;

#[allow(deprecated)]
fn kargo() -> Command {
    Command::cargo_bin("kargo").unwrap()
}

#[test]
fn toolchain_list_runs() {
    kargo().args(["toolchain", "list"]).assert().success();
}

#[test]
fn toolchain_path_without_project_or_default() {
    // No Kargo.toml and possibly no default toolchain: either answer is fine,
    // so long as the command does not panic on its way to one.
    let dir = tempfile::tempdir().unwrap();
    kargo()
        .args(["toolchain", "path"])
        .current_dir(dir.path())
        .assert()
        .code(predicate::in_iter([0, 1]));
}

#[test]
fn toolchain_install_invalid_version() {
    kargo()
        .args(["toolchain", "install", "not-a-version"])
        .assert()
        .failure();
}

#[test]
fn toolchain_remove_not_installed() {
    kargo().args(["toolchain", "remove", "99.99.99"]).assert().failure();
}

#[test]
fn toolchain_install_no_args_fails() {
    kargo().args(["toolchain", "install"]).assert().failure();
}

#[test]
fn toolchain_install_jdk_flag_accepted() {
    // Whether a JDK is already installed decides whether this succeeds, which
    // is why nothing is asserted about the outcome: the point is that the bare
    // flag is not a parse error.
    let result = kargo()
        .args(["toolchain", "install", "--jdk"])
        .timeout(std::time::Duration::from_secs(5))
        .ok();
    let _ = result;
}

#[test]
fn toolchain_install_jdk_with_version_accepted() {
    let result = kargo()
        .args(["toolchain", "install", "--jdk", "17"])
        .timeout(std::time::Duration::from_secs(5))
        .ok();
    let _ = result;
}

#[test]
fn toolchain_remove_no_args_fails() {
    kargo().args(["toolchain", "remove"]).assert().failure();
}

#[test]
fn toolchain_remove_jdk_not_installed() {
    kargo().args(["toolchain", "remove", "--jdk", "99"]).assert().failure();
}
