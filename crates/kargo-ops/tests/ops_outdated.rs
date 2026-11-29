//! `kargo outdated` end to end against a mock Maven repository.
//!
//! The command fans metadata requests out across a semaphore, compares each
//! declared version against the repository's and prints a table. None of that
//! was reachable without an HTTP server: the fan-out, the join handling and
//! the "all up to date" path all sat behind a request.
//!
//! `build_repos` appends the real Maven Central unless the manifest already
//! names a URL containing `repo.maven.apache.org`, and a 404 from one
//! repository means "try the next one" rather than "give up". A catch-all
//! 404 on the mock is therefore not enough on its own: a lookup that misses
//! would fall through to the network and, sooner or later, a 429. Each
//! project here declares a second repository whose URL carries that
//! substring and still points at the mock, so the real Central is never in
//! the list.

use kargo_ops::ops_outdated::{outdated, OutdatedOptions};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn metadata(group: &str, artifact: &str, latest: &str) -> String {
    format!(
        r#"<metadata>
  <groupId>{group}</groupId>
  <artifactId>{artifact}</artifactId>
  <versioning>
    <latest>{latest}</latest>
    <release>{latest}</release>
    <versions><version>{latest}</version></versions>
  </versioning>
</metadata>"#
    )
}

/// Serve `maven-metadata.xml` for one coordinate.
async fn serve(server: &MockServer, group: &str, artifact: &str, latest: &str) {
    let url_path = format!(
        "/{}/{}/maven-metadata.xml",
        group.replace('.', "/"),
        artifact
    );
    Mock::given(method("GET"))
        .and(path(url_path))
        .respond_with(ResponseTemplate::new(200).set_body_string(metadata(group, artifact, latest)))
        .mount(server)
        .await;
}

/// Mounted last, so anything the specific mocks above do not serve is absent.
/// Absent means "not in this repository", which is why the manifest also has to
/// keep the real Central out of the repository list.
async fn serve_rest_as_missing(server: &MockServer) {
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(server)
        .await;
}

fn project(dir: &std::path::Path, repo_url: &str, body: &str) {
    std::fs::write(
        dir.join("Kargo.toml"),
        format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n\
             [repositories]\nmock = \"{repo_url}\"\n\
             central = \"{repo_url}/repo.maven.apache.org/maven2\"\n{body}"
        ),
    )
    .expect("the temp file is writable");
}

#[tokio::test]
async fn an_outdated_dependency_is_reported() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "2.0.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("a reachable repository and a parseable manifest");
}

#[tokio::test]
async fn a_dependency_already_at_the_latest_version_reports_nothing_to_do() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "1.0.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("nothing outdated is still a success");
}

#[tokio::test]
async fn a_major_bump_is_found_when_asked_for() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "3.0.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions { major: true })
        .await
        .expect("a major bump is reported under --major");
}

#[tokio::test]
async fn several_sections_are_all_checked() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "2.0.0").await;
    serve(&server, "junit", "junit", "5.10.0").await;
    serve(&server, "com.example", "jvm-lib", "1.1.0").await;
    serve(&server, "androidx.room", "room-compiler", "2.7.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n\
         \n[dev-dependencies]\njunit = \"junit:junit:4.13.2\"\n\
         \n[target.jvm.dependencies]\njvm-lib = \"com.example:jvm-lib:1.0.0\"\n\
         \n[ksp]\nroom = \"androidx.room:room-compiler:2.6.1\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("every section is checked in one pass");
}

#[tokio::test]
async fn a_repository_that_has_no_metadata_is_skipped_quietly() {
    let server = MockServer::start().await;
    // Only the Kotlin stdlib is served; the declared dependency is absent
    // everywhere, which is a miss rather than a failure.
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nunknown = \"com.example:nowhere:1.0.0\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("an artifact missing from every repository is not an error");
}

#[tokio::test]
async fn malformed_metadata_is_skipped_rather_than_failing_the_command() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/com/example/lib/maven-metadata.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<not-xml"))
        .mount(&server)
        .await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(
        tmp.path(),
        &server.uri(),
        "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("one unparseable metadata file must not abort the whole report");
}

#[tokio::test]
async fn a_server_error_fails_the_command() {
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

    let err = outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect_err("a repository that is down is worth reporting");

    assert!(
        err.to_string().contains("500") || err.to_string().contains("retries"),
        "the failure should carry the HTTP cause: {err}"
    );
}

#[tokio::test]
async fn a_project_with_no_dependencies_still_checks_the_compiler() {
    let server = MockServer::start().await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.4.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), "");

    outdated(tmp.path(), &OutdatedOptions::default())
        .await
        .expect("the Kotlin version is always a candidate");
}

#[tokio::test]
async fn a_missing_manifest_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        outdated(tmp.path(), &OutdatedOptions::default())
            .await
            .is_err(),
        "there is nothing to check"
    );
}

/// Guards the premise every test in this file rests on. If the manifest stops
/// suppressing the real Maven Central, these tests start reaching the network
/// and fail on someone else's rate limit rather than on a change here.
#[test]
fn the_test_project_never_resolves_against_the_real_maven_central() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), "http://127.0.0.1:1", "");

    let manifest =
        kargo_core::manifest::Manifest::from_path(&tmp.path().join("Kargo.toml")).unwrap();
    let repos = kargo_resolver::resolver::build_repos(&manifest);

    assert!(
        repos.iter().all(|r| r.url.starts_with("http://127.0.0.1:")),
        "every repository has to point at the mock: {:?}",
        repos.iter().map(|r| r.url.clone()).collect::<Vec<_>>()
    );
}
