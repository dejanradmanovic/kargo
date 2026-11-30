//! Assembling an effective POM from a mock repository: the parent chain
//! fetched and applied, BOM imports resolved, managed scopes carried.
//!
//! The POMs are real XML files under `tests/fixtures/mock-repo`, served over
//! HTTP in Maven layout, rather than hand-built `Pom` values. The defect this
//! covers (kargo#179) was not in the merge -- `apply_parent` and `bom_imports`
//! were already correct and tested -- but in nothing fetching the POMs to
//! merge, and a test that assembles its own inputs cannot see that.
//!
//! `com.example:app:1.0.0` is the fixture graph's entry point: a module POM
//! whose four dependencies all take their version from somewhere else. Each
//! fixture says in a comment what it is there to pin.

use std::path::{Path, PathBuf};

use kargo_core::manifest::RepositoryEntry;
use kargo_maven::cache::LocalCache;
use kargo_maven::download::build_client;
use kargo_maven::pom::effective::Source;
use kargo_maven::pom::Pom;
use kargo_maven::repository::Repository;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The whole fixture repository: the coordinates [`repository`] serves.
const FIXTURES: [(&str, &str, &str); 6] = [
    ("com.example", "app", "1.0.0"),
    ("com.example", "parent", "1.0.0"),
    ("com.example", "grandparent", "1.0.0"),
    ("com.example", "bom", "3.0.0"),
    ("com.example", "nested", "4.0.0"),
    ("com.example", "core", "2.5.0"),
];

fn mock_repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("mock-repo")
}

/// Serve one fixture POM at its Maven layout path.
async fn serve(server: &MockServer, group: &str, artifact: &str, version: &str) {
    let layout = format!(
        "{}/{artifact}/{version}/{artifact}-{version}.pom",
        group.replace('.', "/")
    );
    let xml = std::fs::read_to_string(mock_repo().join(&layout))
        .unwrap_or_else(|e| panic!("fixture {layout} is missing: {e}"));

    Mock::given(method("GET"))
        .and(path(format!("/{layout}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(xml))
        .mount(server)
        .await;
}

/// Everything 404s, so an unmocked coordinate is a miss rather than a hang.
async fn serve_nothing_else(server: &MockServer) {
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(server)
        .await;
}

/// A server with the fixture repository on it.
async fn repository() -> MockServer {
    let server = MockServer::start().await;
    for (group, artifact, version) in FIXTURES {
        serve(&server, group, artifact, version).await;
    }
    serve_nothing_else(&server).await;
    server
}

/// Resolve one coordinate against a server, through a throwaway cache.
async fn resolve(server: &MockServer, artifact: &str, version: &str) -> Option<Pom> {
    let tmp = tempfile::tempdir().expect("a temp dir for the cache");
    let cache = LocalCache::new(tmp.path());
    let client = build_client().expect("the client builder is given no invalid option");
    let repos = [Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()))];

    Source::new(&client, &repos, &cache)
        .resolve("com.example", artifact, version)
        .await
        .expect("a served POM is not a failure")
}

#[tokio::test]
async fn a_version_managed_by_the_parent_is_found() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.managed_version("com.example", "core"),
        Some("2.5.0"),
        "the parent manages core; without fetching it the dependency has no version \
         and is dropped from the graph"
    );
}

#[tokio::test]
async fn a_managed_version_written_as_a_property_is_interpolated() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");
    let core = app.managed_version("com.example", "core");

    assert!(
        !core.expect("core is managed").contains("${"),
        "the property lives in the parent, so interpolation has to run after \
         inheritance: {core:?}"
    );
}

#[tokio::test]
async fn the_chain_is_followed_past_the_first_parent() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.managed_version("com.example", "extra"),
        Some("9.9.9"),
        "extra is managed by the grandparent, which is reached only by \
         following the parent's own parent"
    );
}

#[tokio::test]
async fn a_bom_the_parent_imports_contributes_its_managed_versions() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert!(
        app.managed_version("com.example", "deep").is_some(),
        "the import is declared in the parent, so inheritance has to run before \
         imports are resolved"
    );
}

#[tokio::test]
async fn an_inherited_constraint_beats_an_imported_one() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.managed_version("org.slf4j", "slf4j-api"),
        Some("1.7.36"),
        "the grandparent manages slf4j-api at 1.7.36 and the imported BOM at \
         2.0.17; Maven gives inheritance precedence over an import"
    );
}

#[tokio::test]
async fn a_bom_reached_through_another_bom_is_imported_too() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.managed_version("com.example", "deep"),
        Some("7.0.0"),
        "an import inside an imported BOM is how the Spring and AWS BOMs are built"
    );
}

#[tokio::test]
async fn a_managed_scope_comes_through_with_the_version() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");
    let mockito = app
        .managed("org.mockito", "mockito-core")
        .expect("the parent manages mockito-core");

    assert_eq!(
        mockito.scope.as_deref(),
        Some("test"),
        "dependencyManagement supplies scope as well as version; merging only \
         the version puts a test-only artifact on the compile classpath"
    );
}

#[tokio::test]
async fn the_coordinates_are_inherited_from_the_parent() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(app.group_id.as_deref(), Some("com.example"));
    assert_eq!(
        app.version.as_deref(),
        Some("1.0.0"),
        "app declares neither, which is the normal shape for a module POM"
    );
}

#[tokio::test]
async fn the_declared_dependencies_are_left_alone() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.dependencies.len(),
        4,
        "inheritance constrains versions; it never adds or removes a dependency: {:?}",
        app.dependencies
    );
}

#[tokio::test]
async fn a_raw_pom_carries_none_of_it() {
    let server = repository().await;
    let tmp = tempfile::tempdir().expect("a temp dir for the cache");
    let cache = LocalCache::new(tmp.path());
    let client = build_client().expect("the client builder is given no invalid option");
    let repos = [Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()))];

    let app = Source::new(&client, &repos, &cache)
        .raw("com.example", "app", "1.0.0")
        .await
        .expect("a served POM is not a failure")
        .expect("app is served");

    assert!(
        app.managed_version("com.example", "core").is_none(),
        "raw is the file as published, which is what made the versions invisible"
    );
}

#[tokio::test]
async fn a_missing_parent_leaves_the_rest_of_the_pom_usable() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "app", "1.0.0").await;
    serve_nothing_else(&server).await;

    let app = resolve(&server, "app", "1.0.0")
        .await
        .expect("a parent that 404s is not a failure of the child");

    assert!(
        app.managed_version("com.example", "core").is_none(),
        "there is nowhere left to read the version from"
    );
    assert_eq!(
        app.dependencies.len(),
        4,
        "resolution carries on with what the POM itself declares"
    );
}

#[tokio::test]
async fn a_missing_pom_is_a_miss_rather_than_a_failure() {
    let server = repository().await;

    assert!(
        resolve(&server, "absent", "1.0.0").await.is_none(),
        "the next repository in the list is where resolution looks next"
    );
}

#[tokio::test]
async fn a_parent_cycle_terminates() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "loop", "1.0.0").await;

    // The guard is a depth cap, so the assertion is that this returns at all.
    let pom = resolve(&server, "loop", "1.0.0").await.expect("loop is served");

    assert_eq!(pom.artifact_id.as_deref(), Some("loop"));
}

#[tokio::test]
async fn an_import_cycle_terminates() {
    let server = MockServer::start().await;
    serve(&server, "com.example", "ouroboros", "1.0.0").await;

    let pom = resolve(&server, "ouroboros", "1.0.0")
        .await
        .expect("ouroboros is served");

    assert_eq!(
        pom.managed_version("com.example", "lib"),
        Some("1.2.3"),
        "a BOM that imports itself is still readable"
    );
}

#[tokio::test]
async fn the_parent_is_fetched_once_and_then_cached() {
    let server = MockServer::start().await;
    for (group, artifact, version) in FIXTURES.into_iter().filter(|(_, a, _)| *a != "parent") {
        serve(&server, group, artifact, version).await;
    }
    let parent = std::fs::read_to_string(mock_repo().join("com/example/parent/1.0.0/parent-1.0.0.pom"))
        .expect("the parent fixture");
    Mock::given(method("GET"))
        .and(path("/com/example/parent/1.0.0/parent-1.0.0.pom"))
        .respond_with(ResponseTemplate::new(200).set_body_string(parent))
        .expect(1)
        .mount(&server)
        .await;
    serve_nothing_else(&server).await;

    let tmp = tempfile::tempdir().expect("a temp dir for the cache");
    let cache = LocalCache::new(tmp.path());
    let client = build_client().expect("the client builder is given no invalid option");
    let repos = [Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()))];
    let source = Source::new(&client, &repos, &cache);

    for _ in 0..3 {
        source
            .resolve("com.example", "app", "1.0.0")
            .await
            .expect("app is served");
    }

    // A parent is shared by every module of its project, so re-fetching it for
    // each one would multiply the requests a resolution makes. `expect(1)` is
    // verified when the server drops.
    drop(server);
}

#[tokio::test]
async fn a_license_is_inherited_from_the_top_of_the_chain() {
    let server = repository().await;

    let app = resolve(&server, "app", "1.0.0").await.expect("app is served");

    assert_eq!(
        app.licenses.first().and_then(|l| l.name.as_deref()),
        Some("Apache-2.0"),
        "the grandparent is the only POM in the chain that declares one, which \
         is where a project declares it"
    );
}

#[tokio::test]
async fn a_lineage_carries_the_inheritance_but_not_the_imports() {
    let server = repository().await;
    let tmp = tempfile::tempdir().expect("a temp dir for the cache");
    let cache = LocalCache::new(tmp.path());
    let client = build_client().expect("the client builder is given no invalid option");
    let repos = [Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()))];

    let app = Source::new(&client, &repos, &cache)
        .lineage("com.example", "app", "1.0.0")
        .await
        .expect("a served POM is not a failure")
        .expect("app is served");

    assert_eq!(
        app.managed_version("com.example", "core"),
        Some("2.5.0"),
        "the parent chain is applied"
    );
    assert_eq!(
        app.managed_version("com.example", "deep"),
        None,
        "deep is managed only by an imported BOM, and a caller reading a \
         license should not pay to fetch one"
    );
}
