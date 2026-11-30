//! `kargo publish` is a planned Phase 8 feature. These tests pin the contract
//! it fails under, so the stub cannot start reporting success and so the error
//! keeps pointing at the status page rather than looking like a bug.

use kargo_core::manifest::RepositoryEntry;
use kargo_maven::publish::publish_artifact;
use kargo_maven::repository::MavenRepository;
use kargo_util::errors::KargoError;

fn repository() -> MavenRepository {
    MavenRepository::from_entry(
        "internal",
        &RepositoryEntry::Url("https://repo.example.com/maven".to_string()),
    )
}

#[tokio::test]
async fn publishing_reports_not_implemented() {
    let err = publish_artifact(&repository(), "com.example", "lib", "1.0.0")
        .await
        .expect_err("publishing is not implemented yet");

    let msg = err.to_string();
    assert!(
        msg.contains("kargo publish"),
        "the error should name the command the user ran, got: {msg}"
    );
}

#[tokio::test]
async fn the_not_implemented_error_points_at_the_status_page() {
    let err = publish_artifact(&repository(), "com.example", "lib", "1.0.0")
        .await
        .unwrap_err();

    // miette hard-wraps the help text, so the URL cannot be matched whole.
    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("Publishing is planned")
            && rendered.contains("dejanradmanovic.github.io"),
        "a planned feature should tell the user where to track it, got: {rendered}"
    );
}

#[test]
fn not_implemented_maps_to_its_own_exit_code() {
    let err = KargoError::NotImplemented {
        what: "`kargo publish`".to_string(),
        help: "see the status page".to_string(),
    };

    assert_ne!(
        err.exit_code(),
        0,
        "an unimplemented command must not look like success to a shell"
    );
}
