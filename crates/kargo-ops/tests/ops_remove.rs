//! `kargo remove` across each manifest section, preserving the file's formatting.

use kargo_ops::ops_remove::{remove_dependency, RemoveOptions};

#[test]
fn remove_existing_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[dependencies]
coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"
ktor = "io.ktor:ktor-core:2.3.0"
"#,
    )
    .unwrap();

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "coroutines".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(!content.contains("coroutines"));
    assert!(content.contains("ktor"));
}

#[test]
fn remove_nonexistent_dependency() {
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

    let result = remove_dependency(
        &path,
        &RemoveOptions {
            name: "missing".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    );
    assert!(result.is_err());
}

#[test]
fn remove_dev_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[dependencies]
junit = "junit:junit:4.13.2"

[dev-dependencies]
junit = "junit:junit:4.13.2"
"#,
    )
    .unwrap();

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "junit".to_string(),
            dev: true,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        content.matches("junit:junit:4.13.2").count(),
        1,
        "`--dev` has to remove from [dev-dependencies] only, leaving the \
         same key in [dependencies] alone: {content}"
    );
}

#[test]
fn remove_target_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[target.jvm.dependencies]
jvm-lib = "com.example:jvm-lib:1.0"
other = "com.example:other:1.0"
"#,
    )
    .unwrap();

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "jvm-lib".to_string(),
            dev: false,
            target: Some("jvm".to_string()),
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(!content.contains("jvm-lib"), "got: {content}");
    assert!(content.contains("other"), "got: {content}");
}

#[test]
fn remove_flavor_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[flavor.paid.dependencies]
paid-only = "com.example:paid-only:1.0"
"#,
    )
    .unwrap();

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "paid-only".to_string(),
            dev: false,
            target: Some("jvm".to_string()),
            flavor: Some("paid".to_string()),
        },
    )
    .expect_err("`--target jvm` wins over `--flavor`, and there is no such target table");

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "paid-only".to_string(),
            dev: false,
            target: None,
            flavor: Some("paid".to_string()),
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(!content.contains("paid-only"), "got: {content}");
}

#[test]
fn remove_from_a_section_that_does_not_exist_is_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    std::fs::write(
        &path,
        r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

[dependencies]
lib = "com.example:lib:1.0"
"#,
    )
    .unwrap();

    let result = remove_dependency(
        &path,
        &RemoveOptions {
            name: "lib".to_string(),
            dev: false,
            target: Some("android".to_string()),
            flavor: None,
        },
    );

    assert!(
        result.is_err(),
        "a target table that was never declared holds nothing to remove"
    );
    assert!(
        std::fs::read_to_string(&path).unwrap().contains("lib"),
        "the entry in [dependencies] must not be touched by a `--target` removal"
    );
}

#[test]
fn remove_from_a_missing_manifest_names_the_path() {
    let tmp = tempfile::tempdir().unwrap();

    let err = remove_dependency(
        &tmp.path().join("Kargo.toml"),
        &RemoveOptions {
            name: "lib".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .expect_err("there is no manifest to edit");

    assert!(err.to_string().contains("Kargo.toml"), "got: {err}");
}

#[test]
fn remove_from_an_unparseable_manifest_fails_without_rewriting_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    let broken = "[dependencies\nlib = ";
    std::fs::write(&path, broken).unwrap();

    let err = remove_dependency(
        &path,
        &RemoveOptions {
            name: "lib".to_string(),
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
        "a failed removal must leave the file exactly as it was"
    );
}

#[test]
fn preserves_formatting() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    let original = r#"[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"

# Main dependencies
[dependencies]
coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"
ktor = "io.ktor:ktor-core:2.3.0"
"#;
    std::fs::write(&path, original).unwrap();

    remove_dependency(
        &path,
        &RemoveOptions {
            name: "coroutines".to_string(),
            dev: false,
            target: None,
            flavor: None,
        },
    )
    .unwrap();

    let content = std::fs::read_to_string(&path).unwrap();
    // Comment and other entries preserved
    assert!(content.contains("# Main dependencies"));
    assert!(content.contains("ktor"));
}
