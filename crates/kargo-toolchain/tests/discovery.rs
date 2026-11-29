use std::str::FromStr;

use kargo_toolchain::discovery;
use kargo_toolchain::version::KotlinVersion;

#[tokio::test]
async fn resolve_toolchain_fails_for_missing_version_without_auto_download() {
    let v = KotlinVersion::from_str("99.99.99").unwrap();
    let result = discovery::resolve_toolchain(&v, false, None).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn resolve_project_toolchain_fails_without_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let result = discovery::resolve_project_toolchain(dir.path(), false, None).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn resolve_project_toolchain_reads_manifest() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Kargo.toml"),
        r#"
[package]
name = "test"
version = "0.1.0"
kotlin = "99.99.99"
"#,
    )
    .unwrap();

    let result = discovery::resolve_project_toolchain(dir.path(), false, None).await;
    assert!(result.is_err());
}

// -- launcher --------------------------------------------------------------

#[test]
fn a_launcher_resolves_under_bin_with_the_platform_wrapper() {
    let kotlinc = discovery::launcher(std::path::Path::new("/kotlin/2.3.0"), "kotlinc");

    assert_eq!(
        kotlinc.parent().and_then(std::path::Path::file_name),
        Some(std::ffi::OsStr::new("bin")),
        "every launcher lives in bin/: {kotlinc:?}"
    );
    let name = kotlinc
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    assert_eq!(
        name.ends_with(".bat"),
        cfg!(windows),
        "only the .bat wrapper is a valid executable image on Windows, and \
         spawning the extensionless name there fails: {name}"
    );
}

#[test]
fn each_launcher_name_gets_its_own_path() {
    let home = std::path::Path::new("/kotlin/2.3.0");

    assert_ne!(
        discovery::launcher(home, "kotlinc"),
        discovery::launcher(home, "kotlinc-native"),
        "the native compiler is a separate launcher, looked up the same way"
    );
    assert_ne!(
        discovery::launcher(home, "kotlinc"),
        discovery::launcher(home, "kotlin-daemon-client"),
    );
}

#[test]
fn a_launcher_path_is_rooted_at_the_toolchain_home() {
    let home = std::path::Path::new("/kotlin/2.3.0");

    assert!(
        discovery::launcher(home, "kotlinc").starts_with(home),
        "a launcher is always inside the distribution it belongs to"
    );
}
