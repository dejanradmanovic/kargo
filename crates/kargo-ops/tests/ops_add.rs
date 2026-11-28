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
