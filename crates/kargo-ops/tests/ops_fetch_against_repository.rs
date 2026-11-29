//! `kargo fetch` end to end against a mock Maven repository.
//!
//! Resolution, download, cache population and lockfile writing are one chain,
//! and every link needed a repository. The pure helpers are covered in
//! `ops_fetch.rs`; this covers the chain.

use std::path::Path;

use kargo_core::lockfile::Lockfile;
use kargo_ops::ops_fetch::{fetch, verify_checksums};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn pom_xml(group: &str, artifact: &str, version: &str, deps: &str) -> String {
    format!(
        r#"<project>
  <modelVersion>4.0.0</modelVersion>
  <groupId>{group}</groupId>
  <artifactId>{artifact}</artifactId>
  <version>{version}</version>
  <packaging>jar</packaging>
  <dependencies>{deps}</dependencies>
</project>"#
    )
}

fn dep_xml(group: &str, artifact: &str, version: &str) -> String {
    format!(
        "<dependency><groupId>{group}</groupId><artifactId>{artifact}</artifactId>\
         <version>{version}</version><scope>compile</scope></dependency>"
    )
}

/// Serve the POM and JAR for one coordinate at the standard Maven layout.
async fn serve_artifact(
    server: &MockServer,
    group: &str,
    artifact: &str,
    version: &str,
    deps: &str,
    jar: &[u8],
) {
    let dir = format!("/{}/{artifact}/{version}", group.replace('.', "/"));

    Mock::given(method("GET"))
        .and(path(format!("{dir}/{artifact}-{version}.pom")))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(pom_xml(group, artifact, version, deps)),
        )
        .mount(server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("{dir}/{artifact}-{version}.jar")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jar.to_vec()))
        .mount(server)
        .await;
}

/// Mounted last: anything not served above is simply absent, which keeps the
/// real Maven Central that `build_repos` appends out of reach.
async fn serve_rest_as_missing(server: &MockServer) {
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(server)
        .await;
}

fn project(dir: &Path, repo_url: &str, body: &str) {
    std::fs::write(
        dir.join("Kargo.toml"),
        format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n\
             [repositories]\nmock = \"{repo_url}\"\n{body}"
        ),
    )
    .expect("the temp file is writable");
}

fn lockfile(dir: &Path) -> Lockfile {
    Lockfile::from_path(&dir.join("Kargo.lock")).expect("fetch should have written a lockfile")
}

fn cached_jar(dir: &Path, group: &str, artifact: &str, version: &str) -> std::path::PathBuf {
    dir.join(".kargo")
        .join("dependencies")
        .join(group.replace('.', "/"))
        .join(artifact)
        .join(version)
        .join(format!("{artifact}-{version}.jar"))
}

const JAR: &[u8] = b"PK\x03\x04 pretend this is a jar";

#[tokio::test]
async fn a_declared_dependency_is_downloaded_cached_and_locked() {
    let server = MockServer::start().await;
    serve_artifact(&server, "com.example", "lib", "1.0.0", "", JAR).await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    fetch(tmp.path(), false)
        .await
        .expect("a reachable repository serving the coordinate");

    assert!(
        cached_jar(tmp.path(), "com.example", "lib", "1.0.0").is_file(),
        "the JAR lands in the project cache, which is what the compiler reads"
    );

    let lock = lockfile(tmp.path());
    let pkg = lock
        .package
        .iter()
        .find(|p| p.name == "lib")
        .expect("the dependency is locked");
    assert_eq!(pkg.group, "com.example");
    assert_eq!(pkg.version, "1.0.0");
    assert!(
        pkg.checksum.as_deref().is_some_and(|c| c.len() == 64),
        "a locked package carries the sha256 of what was downloaded: {:?}",
        pkg.checksum
    );
}

#[tokio::test]
async fn a_transitive_dependency_is_resolved_and_locked_too() {
    let server = MockServer::start().await;
    serve_artifact(
        &server,
        "com.example",
        "lib",
        "1.0.0",
        &dep_xml("com.example", "transitive", "2.0.0"),
        JAR,
    )
    .await;
    serve_artifact(&server, "com.example", "transitive", "2.0.0", "", JAR).await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    fetch(tmp.path(), false)
        .await
        .expect("both coordinates are served");

    let lock = lockfile(tmp.path());
    let names: Vec<&str> = lock.package.iter().map(|p| p.name.as_str()).collect();
    assert!(
        names.contains(&"lib") && names.contains(&"transitive"),
        "a dependency of a dependency still has to be downloaded and locked: {names:?}"
    );
    assert!(
        cached_jar(tmp.path(), "com.example", "transitive", "2.0.0").is_file(),
        "the transitive JAR is needed on the classpath as much as the direct one"
    );
}

#[tokio::test]
async fn a_second_fetch_uses_the_cache_instead_of_downloading_again() {
    let server = MockServer::start().await;
    serve_artifact(&server, "com.example", "lib", "1.0.0", "", JAR).await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    fetch(tmp.path(), false).await.expect("the first fetch");
    let first = lockfile(tmp.path());

    fetch(tmp.path(), true)
        .await
        .expect("the second fetch finds everything cached");
    let second = lockfile(tmp.path());

    assert_eq!(
        first.package.len(),
        second.package.len(),
        "re-fetching an unchanged project must not change what is locked"
    );
    assert_eq!(
        first.package.first().and_then(|p| p.checksum.clone()),
        second.package.first().and_then(|p| p.checksum.clone()),
        "the checksum of a cached JAR is recomputed, and has to agree"
    );
}

#[tokio::test]
async fn a_fetch_over_a_corrupted_cache_replaces_the_jar() {
    let server = MockServer::start().await;
    serve_artifact(&server, "com.example", "lib", "1.0.0", "", JAR).await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );
    fetch(tmp.path(), false).await.expect("the first fetch");

    // Tamper with the cached JAR, leaving the lockfile's checksum in place.
    let jar = cached_jar(tmp.path(), "com.example", "lib", "1.0.0");
    std::fs::write(&jar, b"tampered").expect("the cached file is writable");

    fetch(tmp.path(), true)
        .await
        .expect("a cache that disagrees with the lockfile is repaired, not fatal");

    verify_checksums(tmp.path())
        .expect("after re-fetching, the cache and the lockfile agree again");
}

/// A JAR that is absent from every repository is a warning, not an error:
/// BOMs and parent POMs are published without one, and failing the fetch would
/// make them unusable. The cost is that a typo in a coordinate is only visible
/// under `-v`, and then at compile time.
#[tokio::test]
async fn a_dependency_with_no_jar_anywhere_is_locked_without_a_checksum() {
    let server = MockServer::start().await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nnowhere = \"com.example:nowhere:1.0.0\"\n",
    );

    fetch(tmp.path(), true)
        .await
        .expect("a POM-only artifact must not fail the fetch");

    assert!(
        !cached_jar(tmp.path(), "com.example", "nowhere", "1.0.0").exists(),
        "nothing was served, so nothing should have been cached"
    );
    let lock = lockfile(tmp.path());
    let pkg = lock
        .package
        .iter()
        .find(|p| p.name == "nowhere")
        .expect("the declared coordinate is still locked");
    assert_eq!(
        pkg.checksum, None,
        "with no JAR there is nothing to hash, and a checksum here would be a lie"
    );
}

#[tokio::test]
async fn a_project_with_no_dependencies_writes_an_empty_lockfile() {
    let server = MockServer::start().await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), "");

    fetch(tmp.path(), false)
        .await
        .expect("a project with nothing to fetch still succeeds");

    assert!(
        lockfile(tmp.path()).package.is_empty(),
        "an empty lockfile is still a lockfile, and its absence would re-resolve"
    );
}

#[tokio::test]
async fn a_dev_dependency_is_fetched_as_well() {
    let server = MockServer::start().await;
    serve_artifact(&server, "junit", "junit", "4.13.2", "", JAR).await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dev-dependencies]\njunit = \"junit:junit:4.13.2\"\n",
    );

    fetch(tmp.path(), false)
        .await
        .expect("the test classpath needs its dependencies too");

    assert!(cached_jar(tmp.path(), "junit", "junit", "4.13.2").is_file());
}

#[tokio::test]
async fn a_repository_that_is_down_fails_the_fetch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    assert!(
        fetch(tmp.path(), false).await.is_err(),
        "a 5xx from the only repository is not a resolvable project"
    );
}

#[tokio::test]
async fn a_missing_manifest_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        fetch(tmp.path(), false).await.is_err(),
        "there is nothing to fetch"
    );
}
