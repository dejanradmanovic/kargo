//! Resolving an Android library, whose POM says `<packaging>aar</packaging>`.
//!
//! Resolution is where the packaging is learned: the POM is fetched here and
//! nowhere else, and the fetch that follows has to be told which file to ask
//! for. Everything else about an `.aar` behaves as a jar does, transitive
//! dependencies included, so that is pinned too.

use kargo_core::dependency::{AAR_PACKAGING, JAR_PACKAGING};
use kargo_core::manifest::{Manifest, RepositoryEntry};
use kargo_maven::cache::LocalCache;
use kargo_maven::download::build_client;
use kargo_maven::repository::Repository;
use kargo_resolver::resolver::{self, Request, ResolvedArtifact};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// `androidx.appcompat:appcompat:1.7.0`, an `.aar` that depends on a jar.
const APPCOMPAT: &str = r#"<?xml version="1.0"?>
<project>
    <groupId>androidx.appcompat</groupId>
    <artifactId>appcompat</artifactId>
    <version>1.7.0</version>
    <packaging>aar</packaging>
    <dependencies>
        <dependency>
            <groupId>androidx.annotation</groupId>
            <artifactId>annotation</artifactId>
            <version>1.9.1</version>
        </dependency>
    </dependencies>
</project>"#;

/// `androidx.annotation:annotation:1.9.1`, a plain jar reached through the
/// archive above.
const ANNOTATION: &str = r#"<?xml version="1.0"?>
<project>
    <groupId>androidx.annotation</groupId>
    <artifactId>annotation</artifactId>
    <version>1.9.1</version>
</project>"#;

/// `com.google.guava:guava:33.0.0-jre`, whose POM declares the
/// maven-bundle-plugin's OSGi packaging and whose artifact is a plain jar.
const GUAVA: &str = r#"<?xml version="1.0"?>
<project>
    <groupId>com.google.guava</groupId>
    <artifactId>guava</artifactId>
    <version>33.0.0-jre</version>
    <packaging>bundle</packaging>
</project>"#;

async fn repository() -> MockServer {
    let server = MockServer::start().await;
    for (layout, xml) in [
        ("androidx/appcompat/appcompat/1.7.0/appcompat-1.7.0.pom", APPCOMPAT),
        ("androidx/annotation/annotation/1.9.1/annotation-1.9.1.pom", ANNOTATION),
        ("com/google/guava/guava/33.0.0-jre/guava-33.0.0-jre.pom", GUAVA),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/{layout}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(xml))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    server
}

async fn resolved(server: &MockServer) -> Vec<ResolvedArtifact> {
    resolved_from(server, "appcompat = \"androidx.appcompat:appcompat:1.7.0\"").await
}

async fn resolved_from(server: &MockServer, dependency: &str) -> Vec<ResolvedArtifact> {
    let manifest = Manifest::parse_toml(&format!(
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\
         \n[dependencies]\n{dependency}\n"
    ))
    .expect("the test manifest is valid TOML");
    let tmp = tempfile::tempdir().expect("a temp dir for the cache");
    let cache = LocalCache::new(tmp.path());
    let client = build_client().expect("the client builder is given no invalid option");
    let repos = [Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()))];

    resolver::resolve(&Request {
        manifest: &manifest,
        repos: &repos,
        cache: &cache,
        lockfile: None,
        client: &client,
    })
    .await
    .expect("resolution against a served graph succeeds")
    .artifacts
}

fn packaging_of(artifacts: &[ResolvedArtifact], name: &str) -> String {
    artifacts
        .iter()
        .find(|a| a.artifact == name)
        .unwrap_or_else(|| panic!("{name} is not in the resolution: {artifacts:?}"))
        .packaging
        .clone()
}

#[tokio::test]
async fn an_aar_packaging_reaches_the_resolution() {
    let server = repository().await;

    let artifacts = resolved(&server).await;

    assert_eq!(
        packaging_of(&artifacts, "appcompat"),
        AAR_PACKAGING,
        "the POM is read here and nowhere else, so this is where the fetch learns \
         which file to ask a repository for"
    );
}

#[tokio::test]
async fn a_transitive_jar_under_an_aar_resolves_as_a_jar() {
    let server = repository().await;

    let artifacts = resolved(&server).await;

    assert_eq!(
        artifacts.len(),
        2,
        "the archive's own dependencies are walked the way a jar's are: {artifacts:?}"
    );
    assert_eq!(
        packaging_of(&artifacts, "annotation"),
        JAR_PACKAGING,
        "packaging is per coordinate, not inherited down the graph"
    );
}

/// A POM no repository served leaves the coordinate as a jar, which is Maven's
/// default and what the fetch would have asked for before packaging existed.
#[tokio::test]
async fn a_coordinate_with_no_pom_falls_back_to_jar_packaging() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let artifacts = resolved(&server).await;

    assert_eq!(packaging_of(&artifacts, "appcompat"), JAR_PACKAGING);
}

/// The failure this guards against: `<packaging>` is not the file extension.
/// Most of the ecosystem's packagings name a jar under another name, and taking
/// the declared word literally asked Central for `guava-33.0.0-jre.bundle` --
/// which no repository has, so Guava locked with no checksum and reached no
/// classpath.
#[tokio::test]
async fn a_bundle_packaging_resolves_as_the_jar_it_is() {
    let server = repository().await;

    let artifacts = resolved_from(&server, "guava = \"com.google.guava:guava:33.0.0-jre\"").await;

    assert_eq!(
        packaging_of(&artifacts, "guava"),
        JAR_PACKAGING,
        "`bundle` is the maven-bundle-plugin's packaging; the artifact beside that POM \
         is `guava-33.0.0-jre.jar`"
    );
}
