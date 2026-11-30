//! `Package` accessors and the directories it resolves against its root.

use std::path::{Path, PathBuf};

use kargo_core::manifest::Manifest;
use kargo_core::package::Package;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/fixtures")
}

fn simple_jvm_package(root_dir: &Path) -> Package {
    let manifest_path = fixtures_dir().join("simple-jvm.toml");
    Package {
        manifest: Manifest::from_path(&manifest_path).unwrap(),
        manifest_path,
        root_dir: root_dir.to_path_buf(),
    }
}

#[test]
fn accessors_read_through_to_the_manifest() {
    let package = simple_jvm_package(Path::new("/projects/app"));
    assert_eq!(package.name(), "my-jvm-app", "name comes from [package]");
    assert_eq!(package.version(), "0.1.0", "version comes from [package]");
    assert_eq!(
        package.kotlin_version(),
        "2.3.0",
        "kotlin_version is the compiler version, not the package version"
    );
}

#[test]
fn directories_are_resolved_against_the_package_root() {
    let root = Path::new("/projects/app");
    let package = simple_jvm_package(root);
    assert_eq!(package.src_dir(), root.join("src"));
    assert_eq!(package.build_dir(), root.join("build"));
}

#[test]
fn directories_follow_the_root_rather_than_the_manifest_path() {
    let package = simple_jvm_package(Path::new("relative/root"));
    assert_eq!(
        package.src_dir(),
        Path::new("relative/root/src"),
        "a relative root should stay relative, not absolutize against the manifest"
    );
    assert!(
        !package.build_dir().starts_with(fixtures_dir()),
        "build_dir must not be derived from manifest_path"
    );
}
