//! Repository URL construction, and parsing a repository entry out of a manifest.

use kargo_core::manifest::RepositoryEntry;
use kargo_maven::repository::MavenRepository;

#[test]
fn coordinate_path_replaces_dots() {
    let path = MavenRepository::coordinate_path("org.jetbrains.kotlinx", "kotlinx-coroutines-core", "1.8.0");
    assert_eq!(path, "org/jetbrains/kotlinx/kotlinx-coroutines-core/1.8.0");
}

#[test]
fn pom_url_format() {
    let repo = MavenRepository::maven_central();
    let url = repo.pom_url("org.jetbrains.kotlinx", "kotlinx-coroutines-core", "1.8.0");
    assert_eq!(
        url,
        "https://repo.maven.apache.org/maven2/org/jetbrains/kotlinx/kotlinx-coroutines-core/1.8.0/kotlinx-coroutines-core-1.8.0.pom"
    );
}

#[test]
fn jar_url_with_classifier() {
    let repo = MavenRepository::maven_central();
    let url = repo.jar_url("com.example", "my-lib", "1.0", Some("sources"));
    assert!(url.ends_with("my-lib-1.0-sources.jar"));
}

#[test]
fn jar_url_without_classifier() {
    let repo = MavenRepository::maven_central();
    let url = repo.jar_url("com.example", "my-lib", "1.0", None);
    assert!(url.ends_with("my-lib-1.0.jar"));
}

#[test]
fn metadata_url_format() {
    let repo = MavenRepository::maven_central();
    let url = repo.metadata_url("org.jetbrains.kotlinx", "kotlinx-coroutines-core");
    assert_eq!(
        url,
        "https://repo.maven.apache.org/maven2/org/jetbrains/kotlinx/kotlinx-coroutines-core/maven-metadata.xml"
    );
}

#[test]
fn from_entry_url() {
    let entry = RepositoryEntry::Url("https://repo.example.com/maven/".to_string());
    let repo = MavenRepository::from_entry("test", &entry);
    assert_eq!(repo.url, "https://repo.example.com/maven");
    assert!(!repo.has_auth());
}

#[test]
fn from_entry_detailed_with_auth() {
    let entry = RepositoryEntry::Detailed {
        url: "https://nexus.co/maven".to_string(),
        auth: None,
        username: Some("user".to_string()),
        password: Some("pass".to_string()),
    };
    let repo = MavenRepository::from_entry("nexus", &entry);
    assert!(repo.has_auth());
    assert_eq!(repo.username.as_deref(), Some("user"));
}
