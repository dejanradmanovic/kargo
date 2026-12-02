//! End-to-end build of what `kargo new --template android` scaffolds.
//!
//! The template's `MainActivity` opens with `import android.os.Bundle` and
//! `import androidx.appcompat.app.AppCompatActivity`. The first needs the
//! platform JAR on the compile classpath and the second needs an `.aar`
//! resolved, fetched and unpacked — so the one command that creates an Android
//! project is also the smallest honest test of both, and nothing short of a
//! real build exercises them together.
//!
//! Doubly opt-in, like the targets next door: `KARGO_E2E` for the network, and
//! an installed Android platform for the compile classpath. Each test points
//! `compile-sdk` at a level it has seen on disk rather than at the template's
//! default, so a machine without that default is a skip and never a surprise
//! SDK download.

#[macro_use]
mod support;

use std::path::{Path, PathBuf};

use support::{installed_android_platforms, kargo_ok, lockfile_text, set_compile_sdk, walk};

const PROJECT: &str = "android-template-app";

/// `build/android/<profile>`, which is where an Android build writes.
fn android_build_dir(project: &Path, profile: &str) -> PathBuf {
    project.join("build").join("android").join(profile)
}

/// Scaffold the template into `tmp` with `compile-sdk` set to `level`.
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

    // Nothing in the scaffolded activity resolves without both halves of this
    // ticket: `android.os.Bundle` comes from the platform JAR and
    // `AppCompatActivity` from an `.aar`'s `classes.jar`.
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
        again.combined().contains("up-to-date"),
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

    // An `.aar` is checksummed and locked exactly as a jar is.
    let appcompat = lock
        .split("[[package]]")
        .find(|entry| entry.contains("name = \"appcompat\""))
        .expect("the entry is in the file");
    assert!(
        appcompat.contains("checksum = \"") && appcompat.contains("maven.google.com"),
        "the archive's digest and the repository that served it are what make the \
         lockfile reproducible:\n{appcompat}"
    );
}

/// The platform JAR is `android.jar` under every API level, so a fingerprint
/// that read only its filename would call the second build up-to-date and reuse
/// classes compiled against the other platform.
///
/// Needs two installed platforms, and uses only those two, so moving between
/// them downloads nothing.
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
        !moved.combined().contains("up-to-date"),
        "compile-sdk moved from android-{} to android-{}, which is a different set of \
         classes to compile against:\n{}",
        installed[0],
        installed[1],
        moved.combined()
    );
}
