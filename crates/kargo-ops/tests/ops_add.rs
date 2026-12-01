//! `kargo add` writing into each manifest section, and the failures that leave the file
//! untouched.
//!
//! A coordinate with no version sends `add` to `maven-metadata.xml`, so those
//! cases run against a wiremock repository. `build_repos` appends the real
//! Maven Central unless the manifest already names a URL containing
//! `repo.maven.apache.org`, and a repository that answers nothing means "try
//! the next one" — so every manifest here declares a second repository whose
//! URL carries that substring and still points at the mock. Without it a
//! lookup that misses would fall through to the real Central and, sooner or
//! later, a 429.
//!
//! `--offline` lives in `ops_add_offline.rs`: the switch is process-wide.

use std::path::Path;

use kargo_ops::ops_add::{add_dependency, AddOptions};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The options for a plain `kargo add <spec>`, for tests to vary one field of.
fn options(spec: &str) -> AddOptions {
    AddOptions {
        spec: spec.to_string(),
        version: None,
        rename: None,
        dev: false,
        target: None,
        flavor: None,
    }
}

fn manifest(dir: &Path, body: &str) -> std::path::PathBuf {
    let path = dir.join("Kargo.toml");
    std::fs::write(
        &path,
        format!("[package]\nname = \"test\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n{body}"),
    )
    .expect("the temp dir is writable");
    path
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the manifest was written")
}

#[tokio::test]
async fn add_to_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "[dependencies]\n");

    add_dependency(&path, &options("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"))
        .await
        .unwrap();

    let content = read(&path);
    assert!(content.contains("kotlinx-coroutines-core"));
    assert!(content.contains("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"));
}

#[tokio::test]
async fn add_dev_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    add_dependency(
        &path,
        &AddOptions {
            dev: true,
            ..options("junit:junit:4.13.2")
        },
    )
    .await
    .unwrap();

    let content = read(&path);
    assert!(content.contains("[dev-dependencies]"));
    assert!(content.contains("junit"));
}

#[tokio::test]
async fn add_target_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    add_dependency(
        &path,
        &AddOptions {
            target: Some("jvm".to_string()),
            ..options("org.example:jvm-lib:1.0")
        },
    )
    .await
    .unwrap();

    let content = read(&path);
    assert!(content.contains("[target.jvm.dependencies]"));
    assert!(content.contains("jvm-lib"));
}

#[tokio::test]
async fn add_flavor_dependency() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    add_dependency(
        &path,
        &AddOptions {
            flavor: Some("paid".to_string()),
            ..options("com.example:paid-only:1.0")
        },
    )
    .await
    .unwrap();

    let content = read(&path);
    assert!(
        content.contains("[flavor.paid.dependencies]"),
        "the flavor table has to be created, not merged into [dependencies]: {content}"
    );
    assert!(content.contains("paid-only"));
}

#[tokio::test]
async fn add_overwrites_an_existing_version_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(
        tmp.path(),
        "# keep me\n[dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
    );

    add_dependency(&path, &options("com.example:lib:2.0.0")).await.unwrap();

    let content = read(&path);
    assert!(
        content.contains("com.example:lib:2.0.0") && !content.contains("com.example:lib:1.0.0"),
        "re-adding a dependency is how a version is bumped, so the old one has to go: {content}"
    );
    assert!(
        content.contains("# keep me"),
        "the edit is format-preserving: {content}"
    );
}

/// kargo#186: nine `kargo add` calls left `[dependencies]` in call order, so
/// the section drifted out of the alphabetical order the manifest reference
/// promises and later diffs were noisier than the change.
#[tokio::test]
async fn an_added_dependency_lands_in_alphabetical_order() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(
        tmp.path(),
        "[dependencies]\nalpha = \"com.example:alpha:1.0\"\nzulu = \"com.example:zulu:1.0\"\n",
    );

    add_dependency(&path, &options("com.example:mike:1.0")).await.unwrap();

    let content = read(&path);
    let at = |needle: &str| {
        content
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} missing: {content}"))
    };
    assert!(
        at("alpha =") < at("mike =") && at("mike =") < at("zulu ="),
        "appending would have put mike after zulu: {content}"
    );
}

#[tokio::test]
async fn add_to_a_missing_manifest_names_the_path() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");

    let err = add_dependency(&path, &options("com.example:lib:1.0"))
        .await
        .expect_err("there is no manifest to edit");

    assert!(
        err.to_string().contains("Kargo.toml"),
        "the message has to say which file could not be read: {err}"
    );
}

#[tokio::test]
async fn add_to_an_unparseable_manifest_fails_without_rewriting_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Kargo.toml");
    let broken = "[package\nname = \"test\"\n";
    std::fs::write(&path, broken).unwrap();

    let err = add_dependency(&path, &options("com.example:lib:1.0"))
        .await
        .expect_err("a manifest that does not parse cannot be edited");

    assert!(err.to_string().contains("parse"), "got: {err}");
    assert_eq!(
        read(&path),
        broken,
        "a failed add must leave the file exactly as it was"
    );
}

#[tokio::test]
async fn invalid_spec() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    let err = add_dependency(&path, &options("invalid-spec"))
        .await
        .expect_err("one segment is not a coordinate");

    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("group:artifact"),
        "the help names the accepted forms: {rendered}"
    );
}

/// A `-jvm` or `-core` suffix makes a Kotlin artifact id easy to mistype, so
/// the key the dependency is filed under is worth being able to choose.
#[tokio::test]
async fn rename_files_the_dependency_under_the_key_it_is_given() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    let added = add_dependency(
        &path,
        &AddOptions {
            rename: Some("ktor-server".to_string()),
            ..options("io.ktor:ktor-server-core-jvm:3.6.2")
        },
    )
    .await
    .unwrap();

    assert_eq!(added.key, "ktor-server");
    let content = read(&path);
    assert!(
        content.contains("ktor-server = \"io.ktor:ktor-server-core-jvm:3.6.2\""),
        "the key is the alias and the value keeps the real coordinate: {content}"
    );
}

/// Serve a `maven-metadata.xml` for one coordinate, and nothing else.
async fn serve_metadata(server: &MockServer, group: &str, artifact: &str, versioning: &str) {
    let url = format!("/{}/{artifact}/maven-metadata.xml", group.replace('.', "/"));
    Mock::given(method("GET"))
        .and(path(url))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!("<metadata><versioning>{versioning}</versioning></metadata>")),
        )
        .mount(server)
        .await;
}

/// A manifest whose only repositories are the mock, including under a URL
/// carrying `repo.maven.apache.org` so the real Central is never appended.
fn manifest_against(dir: &Path, server: &MockServer) -> std::path::PathBuf {
    let uri = server.uri();
    manifest(
        dir,
        &format!("[repositories]\nmock = \"{uri}\"\ncentral = \"{uri}/repo.maven.apache.org/maven2\"\n"),
    )
}

#[tokio::test]
async fn a_coordinate_without_a_version_takes_the_current_release() {
    let server = MockServer::start().await;
    serve_metadata(
        &server,
        "io.ktor",
        "ktor-server-core-jvm",
        "<latest>3.7.0-SNAPSHOT</latest><release>3.6.2</release>",
    )
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest_against(tmp.path(), &server);

    let added = add_dependency(&path, &options("io.ktor:ktor-server-core-jvm"))
        .await
        .expect("the mock advertises a release");

    assert_eq!(added.coordinate, "io.ktor:ktor-server-core-jvm:3.6.2");
    assert!(
        added.discovered,
        "the caller reports a version nobody typed differently, so it has to be flagged"
    );
    assert!(
        read(&path).contains("io.ktor:ktor-server-core-jvm:3.6.2"),
        "the resolved version is what gets written: {}",
        read(&path)
    );
}

/// `<latest>` can name a staged snapshot. Writing one into a manifest would
/// leave a project whose plain `kargo build` cannot resolve its own
/// dependency.
#[tokio::test]
async fn the_version_chosen_is_never_a_snapshot() {
    let server = MockServer::start().await;
    serve_metadata(
        &server,
        "com.example",
        "lib",
        "<latest>2.0.0-SNAPSHOT</latest>\
         <versions><version>1.4.0</version><version>2.0.0-SNAPSHOT</version></versions>",
    )
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest_against(tmp.path(), &server);

    let added = add_dependency(&path, &options("com.example:lib"))
        .await
        .expect("a non-snapshot version is listed");

    assert_eq!(
        added.coordinate, "com.example:lib:1.4.0",
        "the newest release, not the newest build"
    );
}

#[tokio::test]
async fn the_version_flag_is_the_explicit_spelling_and_reaches_no_repository() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest_against(tmp.path(), &server);

    let added = add_dependency(
        &path,
        &AddOptions {
            version: Some("9.9.9".to_string()),
            ..options("com.example:lib")
        },
    )
    .await
    .expect("a version was given, so nothing has to be looked up");

    assert_eq!(added.coordinate, "com.example:lib:9.9.9");
    assert!(!added.discovered, "a version the user typed is not a discovered one");
    assert!(
        server.received_requests().await.is_some_and(|r| r.is_empty()),
        "an explicit version must not cost a round trip"
    );
}

#[tokio::test]
async fn naming_the_version_twice_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest(tmp.path(), "");

    let err = add_dependency(
        &path,
        &AddOptions {
            version: Some("2.0.0".to_string()),
            ..options("com.example:lib:1.0.0")
        },
    )
    .await
    .expect_err("the two spellings disagree and picking one would install a surprise");

    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("already names a version"),
        "the message says which half is redundant: {rendered}"
    );
    assert!(
        !read(&path).contains("com.example:lib"),
        "a refused add writes nothing: {}",
        read(&path)
    );
}

/// A 404 from every repository is a typo far more often than an outage, so the
/// error names the coordinate and where it looked rather than the status code.
#[tokio::test]
async fn a_coordinate_no_repository_serves_names_the_repositories_it_asked() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let path = manifest_against(tmp.path(), &server);

    let err = add_dependency(&path, &options("io.ktor:ktor-server-cor-jvm"))
        .await
        .expect_err("nothing serves a mistyped artifact id");

    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("No versions found for io.ktor:ktor-server-cor-jvm"),
        "the coordinate as typed is what the reader has to compare: {rendered}"
    );
    assert!(
        rendered.contains(&server.uri()),
        "and the repositories asked, to tell a typo from a missing repository: {rendered}"
    );
    assert!(
        !read(&path).contains("ktor-server-cor-jvm"),
        "a failed lookup writes nothing: {}",
        read(&path)
    );
}
