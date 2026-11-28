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
