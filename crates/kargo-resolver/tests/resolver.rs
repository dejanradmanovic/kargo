use kargo_core::manifest::Manifest;
use kargo_resolver::resolver::build_repos;

#[test]
fn build_repos_includes_central() {
    let manifest = Manifest::parse_toml(
        r#"
[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
    )
    .unwrap();
    let repos = build_repos(&manifest);
    assert!(!repos.is_empty());
    assert!(repos.iter().any(|r| r.url.contains("maven.apache.org")));
}
