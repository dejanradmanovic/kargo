//! `kargo fetch` end to end against a mock Maven repository.
//!
//! Resolution, download, cache population and lockfile writing are one chain,
//! and every link needed a repository. The pure helpers are covered in
//! `ops_fetch.rs`; this covers the chain.
//!
//! `build_repos` appends the real Maven Central unless the manifest already
//! names a URL containing `repo.maven.apache.org`, and a 404 from one
//! repository means "try the next one" rather than "give up". A catch-all
//! 404 on the mock is therefore not enough on its own: a lookup that misses
//! would fall through to the network and, sooner or later, a 429. Each
//! project here declares a second repository whose URL carries that
//! substring and still points at the mock, so the real Central is never in
//! the list.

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
async fn serve_artifact(server: &MockServer, group: &str, artifact: &str, version: &str, deps: &str, jar: &[u8]) {
    let dir = format!("/{}/{artifact}/{version}", group.replace('.', "/"));

    Mock::given(method("GET"))
        .and(path(format!("{dir}/{artifact}-{version}.pom")))
        .respond_with(ResponseTemplate::new(200).set_body_string(pom_xml(group, artifact, version, deps)))
        .mount(server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("{dir}/{artifact}-{version}.jar")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jar.to_vec()))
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

fn project(dir: &Path, repo_url: &str, body: &str) {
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

fn lockfile(dir: &Path) -> Lockfile {
    Lockfile::from_path(&dir.join("Kargo.lock")).expect("fetch should have written a lockfile")
}

/// Where a fetched jar lands, inside the store this test relocated.
fn cached_jar(_dir: &Path, group: &str, artifact: &str, version: &str) -> std::path::PathBuf {
    kargo_maven::cache::shared_store()
        .join(group.replace('.', "/"))
        .join(artifact)
        .join(version)
        .join(format!("{artifact}-{version}.jar"))
}

/// A lock held for the length of a test, serialising these against each other.
///
/// Tokio's rather than `std`'s, because a test holds it across every await in
/// its body.
static STORE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Point `KARGO_HOME` at a store of this test's own.
///
/// The artifact store is machine-wide (kargo#189), so a test that left it
/// alone would read and write the developer's real cache -- and could pass
/// because of something another project had downloaded. The variable belongs
/// to the process, so the guard serialises these tests too; the returned
/// directory has to stay alive for the length of the test.
async fn isolated_store() -> (tokio::sync::MutexGuard<'static, ()>, tempfile::TempDir) {
    let guard = STORE.lock().await;
    let home = tempfile::tempdir().expect("a temp dir is available");
    std::env::set_var("KARGO_HOME", home.path());
    (guard, home)
}

const JAR: &[u8] = b"PK\x03\x04 pretend this is a jar";

#[tokio::test]
async fn a_declared_dependency_is_downloaded_cached_and_locked() {
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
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

    fetch(tmp.path(), false).await.expect("both coordinates are served");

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
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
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

    verify_checksums(tmp.path()).expect("after re-fetching, the cache and the lockfile agree again");
}

/// A JAR that is absent from every repository is a warning, not an error:
/// BOMs and parent POMs are published without one, and failing the fetch would
/// make them unusable. The cost is that a typo in a coordinate is only visible
/// under `-v`, and then at compile time.
#[tokio::test]
async fn a_dependency_with_no_jar_anywhere_is_locked_without_a_checksum() {
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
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
    let (_store, _home) = isolated_store().await;
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(fetch(tmp.path(), false).await.is_err(), "there is nothing to fetch");
}

/// Guards the premise every test in this file rests on. If the manifest stops
/// suppressing the real Maven Central, these tests start reaching the network
/// and fail on someone else's rate limit rather than on a change here.
#[test]
fn the_test_project_never_resolves_against_the_real_maven_central() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    project(tmp.path(), "http://127.0.0.1:1", "");

    let manifest = kargo_core::manifest::Manifest::from_path(&tmp.path().join("Kargo.toml")).unwrap();
    let repos = kargo_resolver::resolver::build_repos(&manifest);

    assert!(
        repos.iter().all(|r| r.url.starts_with("http://127.0.0.1:")),
        "every repository has to point at the mock: {:?}",
        repos.iter().map(|r| r.url.clone()).collect::<Vec<_>>()
    );
}

/// kargo#185: the lockfile's `source` was `repos.first()` for every package,
/// whoever served it. Wrong for everything behind a secondary repository, and
/// silently plausible, because it always named a repository the project does
/// use. Two repositories where only the second has the jar is the case that
/// tells them apart.
#[tokio::test]
async fn the_lockfile_names_the_repository_that_served_the_jar() {
    // Needed since kargo#189, and this test predates it: without the guard it
    // fetches `com.example:lib:1.0.0` into whichever store `KARGO_HOME` points
    // at *now*, which is another test's isolated directory. That made
    // `a_repository_that_is_down_fails_the_fetch` pass its fetch from a cache
    // it was supposed to find empty, and the failure landed on whichever test
    // lost the race rather than on this one.
    let (_store, _home) = isolated_store().await;
    let empty = MockServer::start().await;
    serve_rest_as_missing(&empty).await;

    let serving = MockServer::start().await;
    serve_artifact(&serving, "com.example", "lib", "1.0.0", "", JAR).await;
    serve_rest_as_missing(&serving).await;

    let tmp = tempfile::tempdir().expect("a temp dir is available");
    std::fs::write(
        tmp.path().join("Kargo.toml"),
        format!(
            "[package]\nname = \"svc\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n\
             [repositories]\nfirst = \"{}\"\nsecond = \"{}\"\n\
             central = \"{}/repo.maven.apache.org\"\n\n\
             [dependencies]\nlib = \"com.example:lib:1.0.0\"\n",
            empty.uri(),
            serving.uri(),
            empty.uri(),
        ),
    )
    .expect("the temp dir is writable");

    fetch(tmp.path(), false).await.expect("the second repository has it");

    let lockfile = Lockfile::from_path(&tmp.path().join("Kargo.lock")).expect("a lockfile was written");
    let locked = lockfile
        .package
        .iter()
        .find(|p| p.name == "lib")
        .expect("lib is locked");

    assert_eq!(
        locked.source.as_deref(),
        Some(serving.uri().as_str()),
        "the field reads as provenance, so it has to name the repository that \
         actually answered, not the first one configured"
    );
}
