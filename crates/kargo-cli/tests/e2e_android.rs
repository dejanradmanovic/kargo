//! End-to-end build of what `kargo new --template android` scaffolds.

#[macro_use]
mod support;

use std::path::{Path, PathBuf};

use support::{installed_android_platforms, kargo_ok, lockfile_text, set_compile_sdk, walk};

const PROJECT: &str = "android-template-app";

fn android_build_dir(project: &Path, profile: &str) -> PathBuf {
    project.join("build").join("android").join(profile)
}

fn scaffold(tmp: &Path, level: u32) -> PathBuf {
    kargo_ok(tmp, &["new", PROJECT, "--template", "android"]);
    let dir = tmp.join(PROJECT);
    set_compile_sdk(&dir, level);
    dir
}

#[test]
fn the_android_template_builds_against_the_platform_and_an_aar() {
    require_android_platforms!("the_android_template_builds_against_the_platform_and_an_aar", 1);
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let dir = scaffold(tmp.path(), installed_android_platforms()[0]);

    let build = kargo_ok(&dir, &["build"]);
    assert!(
        !build.combined().contains("unresolved reference"),
        "the template's own imports did not resolve:\n{}",
        build.combined()
    );

    let classes: Vec<String> = walk(&android_build_dir(&dir, "dev").join("classes"))
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    assert!(
        classes.iter().any(|name| name == "MainActivity.class"),
        "the activity did not compile; classes on disk: {classes:?}"
    );

    let again = kargo_ok(&dir, &["build"]);
    assert!(
        again.combined().contains("up-to-date [android"),
        "an unchanged project must not recompile:\n{}",
        again.combined()
    );
}

#[test]
fn an_aar_dependency_is_locked_and_unpacked() {
    require_android_platforms!("an_aar_dependency_is_locked_and_unpacked", 1);
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let dir = scaffold(tmp.path(), installed_android_platforms()[0]);

    kargo_ok(&dir, &["fetch"]);

    let lock = lockfile_text(&dir.join("Kargo.lock"));
    assert!(
        lock.contains("name = \"appcompat\""),
        "the Android library the template depends on is not in the lockfile:\n{lock}"
    );
    assert!(
        lock.contains("packaging = \"aar\""),
        "without the packaging a later build asks the repository for a jar that \
         does not exist:\n{lock}"
    );

    let appcompat = lock
        .split("[[package]]")
        .find(|entry| entry.contains("name = \"appcompat\""))
        .expect("the entry is in the file");
    // Not `source`: only the run that actually downloads the archive records it,
    // so a warm cache leaves it absent.
    assert!(
        appcompat.contains("checksum = \""),
        "the archive is checksummed like any jar:\n{appcompat}"
    );
}

#[test]
fn moving_the_compile_sdk_recompiles() {
    require_android_platforms!("moving_the_compile_sdk_recompiles", 2);
    let installed = installed_android_platforms();
    let tmp = tempfile::TempDir::new().expect("a temp dir is available");
    let dir = scaffold(tmp.path(), installed[0]);

    kargo_ok(&dir, &["build"]);
    set_compile_sdk(&dir, installed[1]);
    let moved = kargo_ok(&dir, &["build"]);

    assert!(
        !moved.combined().contains("up-to-date [android"),
        "compile-sdk moved from android-{} to android-{}, which is a different set of \
         classes to compile against:\n{}",
        installed[0],
        installed[1],
        moved.combined()
    );
}
