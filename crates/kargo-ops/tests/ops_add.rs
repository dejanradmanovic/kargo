//! `kargo add` writing into each manifest section, and the failures that leave the file
//! untouched.

use kargo_ops::ops_add::{add_dependency, AddOptions};

#[test]
fn add_to_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[dependencies]
"#,
    )
    .unwrap();

    add_dependency(
        &path,
        &AddOptions {
            spec: "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("kotlinx-coroutines-core"));
    assert!(content.contains("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"));
}

#[test]
fn add_dev_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
    )
    .unwrap();

    add_dependency(
        &path,
        &AddOptions {
            spec: "junit:junit:4.13.2".to_string(),
            dev: true,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("[dev-dependencies]"));
    assert!(content.contains("junit"));
}

#[test]
fn add_target_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
    )
    .unwrap();

    add_dependency(
        &path,
        &AddOptions {
            spec: "org.example:jvm-lib:1.0".to_string(),
            dev: false,
            target: Some("jvm".to_string()),
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("[target.jvm.dependencies]"));
    assert!(content.contains("jvm-lib"));
}

#[test]
fn add_flavor_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
    )
    .unwrap();

    add_dependency(
        &path,
        &AddOptions {
            spec: "com.example:paid-only:1.0".to_string(),
            dev: false,
            target: None,
            flavor: Some("paid".to_string()),
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(
        content.contains("[flavor.paid.dependencies]"),
        "the flavor table has to be created, not merged into [dependencies]: {content}"
    );
    assert!(content.contains("paid-only"));
}

#[test]
fn add_overwrites_an_existing_version_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

# keep me
[dependencies]
lib = "com.example:lib:1.0.0"
"#,
    )
    .unwrap();

    add_dependency(
        &path,
        &AddOptions {
            spec: "com.example:lib:2.0.0".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(
        content.contains("com.example:lib:2.0.0") && !content.contains("com.example:lib:1.0.0"),
        "re-adding a dependency is how a version is bumped, so the old one has to go: {content}"
    );
    assert!(
        content.contains("# keep me"),
        "the edit is format-preserving: {content}"
    );
}

#[test]
fn add_to_a_missing_manifest_names_the_path() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");

    let err = add_dependency(
        &path,
        &AddOptions {
            spec: "com.example:lib:1.0".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .expect_err("there is no manifest to edit");

    assert!(
        err.to_string().contains("Kargo.toml"),
        "the message has to say which file could not be read: {err}"
    );
}

#[test]
fn add_to_an_unparseable_manifest_fails_without_rewriting_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    let broken = "[package\nname = \"test\"\n";
    std::fs::write(&path, broken).unwrap();

    let err = add_dependency(
        &path,
        &AddOptions {
            spec: "com.example:lib:1.0".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .expect_err("a manifest that does not parse cannot be edited");

    assert!(err.to_string().contains("parse"), "got: {err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        broken,
        "a failed add must leave the file exactly as it was"
    );
}

#[test]
fn invalid_spec() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
    )
    .unwrap();

    let result = add_dependency(
        &path,
        &AddOptions {
            spec: "invalid-spec".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    );
    assert!(result.is_err());
}
