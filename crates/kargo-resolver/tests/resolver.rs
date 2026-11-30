//! Repository list construction: what `build_repos` puts in front of Maven Central.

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

/// `build_repos` always appends Maven Central unless the manifest already
/// names it, which is what keeps a project with a private mirror from
/// silently losing access to the public repository.
mod build_repos {
    use kargo_core::manifest::Manifest;
    use kargo_resolver::resolver::build_repos;

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the test manifest is valid TOML")
    }

    #[test]
    fn a_manifest_with_no_repositories_gets_maven_central() {
        let repos = build_repos(&manifest(""));

        assert_eq!(repos.len(), 1);
        assert!(
            repos[0].url.contains("repo.maven.apache.org"),
            "a project that declares nothing still resolves from Central: {:?}",
            repos[0].url
        );
    }

    #[test]
    fn a_declared_repository_is_tried_before_central() {
        let repos = manifest("\n[repositories]\nmirror = \"https://nexus.example.test/maven\"\n");
        let repos = build_repos(&repos);

        assert_eq!(repos.len(), 2, "the mirror plus Central: {repos:?}");
        assert_eq!(
            repos[0].url, "https://nexus.example.test/maven",
            "a declared repository is queried first, so a mirror can shadow Central"
        );
        assert!(repos[1].url.contains("repo.maven.apache.org"));
    }

    #[test]
    fn central_is_not_appended_twice_when_declared_explicitly() {
        let repos = build_repos(&manifest(
            "\n[repositories]\ncentral = \"https://repo.maven.apache.org/maven2\"\n",
        ));

        assert_eq!(
            repos.len(),
            1,
            "declaring Central explicitly, to control its position, must not \
             produce two copies: {repos:?}"
        );
    }

    #[test]
    fn credentials_on_a_declared_repository_are_carried_through() {
        let repos = build_repos(&manifest(
            "\n[repositories.private]\nurl = \"https://nexus.example.test/maven\"\n\
             username = \"ci\"\npassword = \"s3cret\"\n",
        ));

        let private = repos
            .iter()
            .find(|r| r.name == "private")
            .expect("the declared repository");
        assert_eq!(private.username.as_deref(), Some("ci"));
        assert_eq!(
            private.password.as_deref(),
            Some("s3cret"),
            "without these the request goes out unauthenticated and 401s"
        );
    }

    #[test]
    fn several_declared_repositories_all_survive() {
        let repos = build_repos(&manifest(
            "\n[repositories]\na = \"https://a.example.test/maven\"\n\
             b = \"https://b.example.test/maven\"\n",
        ));

        assert_eq!(repos.len(), 3, "both mirrors plus Central: {repos:?}");
    }
}
