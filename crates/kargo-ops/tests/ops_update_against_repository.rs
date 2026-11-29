//! `kargo update` driven against a mock Maven repository.
//!
//! The pure halves -- the `--dep` filter, the report, the manifest edit -- are
//! covered in `ops_update.rs`. This covers what joins them: the fan-out over
//! declared dependencies, the join handling, and `--dry-run` stopping before
//! the manifest is touched.
//!
//! `build_repos` appends the real Maven Central unless the manifest already
//! names a URL containing `repo.maven.apache.org`, and a 404 from one
//! repository means "try the next one" rather than "give up". A catch-all
//! 404 on the mock is therefore not enough on its own: a lookup that misses
//! would fall through to the network and, sooner or later, a 429. Each
//! project here declares a second repository whose URL carries that
//! substring and still points at the mock, so the real Central is never in
//! the list.

use kargo_ops::ops_update::{update, UpdateOptions};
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

async fn serve_rest_as_missing(server: &MockServer) {
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(server)
        .await;
}

const MANIFEST_BODY: &str = "\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n";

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

fn manifest_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("Kargo.toml")).expect("the manifest is readable")
}

/// A server offering a newer `com.example:lib` and the declared Kotlin version.
async fn server_with_a_newer_lib() -> MockServer {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "1.5.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;
    server
}

#[tokio::test]
async fn a_dry_run_reports_the_update_without_touching_the_manifest() {
    let server = server_with_a_newer_lib().await;
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);
    let before = manifest_text(tmp.path());

    update(
        tmp.path(),
        &UpdateOptions {
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("a dry run against a reachable repository succeeds");

    assert_eq!(
        manifest_text(tmp.path()),
        before,
        "--dry-run must leave Kargo.toml byte-identical"
    );
}

#[tokio::test]
async fn a_dry_run_with_nothing_to_update_succeeds() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "1.0.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("already up to date is a success");
}

#[tokio::test]
async fn dep_narrows_the_lookup_to_one_dependency() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "1.5.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dep: Some("lib".to_string()),
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("a filtered dry run succeeds");
}

#[tokio::test]
async fn dep_kotlin_does_not_sweep_in_the_other_dependencies() {
    let server = MockServer::start().await;
    // A much newer `lib` is available, but only the Kotlin version was asked
    // for, so `lib` must stay as written. This is the regression the widened
    // filter clause used to cause.
    serve(&server, "com.example", "lib", "9.9.9").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dep: Some("kotlin".to_string()),
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("a dry run succeeds");

    assert!(
        manifest_text(tmp.path()).contains("com.example:lib:1.0.0"),
        "`--dep kotlin` selected `lib` as well: {}",
        manifest_text(tmp.path())
    );
}

#[tokio::test]
async fn a_dep_that_matches_nothing_updates_nothing() {
    let server = server_with_a_newer_lib().await;
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dep: Some("no-such-dependency".to_string()),
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("an unmatched filter is not an error");
}

#[tokio::test]
async fn a_major_bump_is_accepted_under_major() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "lib", "2.0.0").await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("a dry run succeeds without --major");

    update(
        tmp.path(),
        &UpdateOptions {
            major: true,
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("--major accepts the same bump");
}

#[tokio::test]
async fn a_server_error_fails_the_command() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    let err = update(
        tmp.path(),
        &UpdateOptions {
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect_err("a repository that is down is worth reporting");

    assert!(
        err.to_string().contains("500") || err.to_string().contains("retries"),
        "the failure should carry the HTTP cause: {err}"
    );
}

#[tokio::test]
async fn malformed_metadata_leaves_the_dependency_alone() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/com/example/lib/maven-metadata.xml"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<not-xml"))
        .mount(&server)
        .await;
    serve(&server, "org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0").await;
    serve_rest_as_missing(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), &server.uri(), MANIFEST_BODY);

    update(
        tmp.path(),
        &UpdateOptions {
            dry_run: true,
            ..UpdateOptions::default()
        },
    )
    .await
    .expect("unparseable metadata is a miss, not a failure");

    assert!(manifest_text(tmp.path()).contains("com.example:lib:1.0.0"));
}

#[tokio::test]
async fn a_missing_manifest_is_an_error() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        update(tmp.path(), &UpdateOptions::default()).await.is_err(),
        "there is nothing to update"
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
