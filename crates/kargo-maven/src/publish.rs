//! Publishing artifacts to Maven repositories with GPG signing.
//!
//! This module will be implemented in Phase 8 (Packaging & Distribution).

use crate::repository::Repository;

/// Publish a JAR + POM + sources to a Maven repository.
///
/// # Not yet implemented
///
/// This is a Phase 8 feature. Calling this will return an error.
///
/// # Errors
///
/// Always: `KargoError::NotImplemented`.
pub async fn artifact(_repo: &Repository, _group: &str, _artifact: &str, _version: &str) -> miette::Result<()> {
    Err(kargo_util::errors::KargoError::NotImplemented {
        what: "`kargo publish`".to_string(),
        help: format!(
            "Publishing is planned; see {}",
            "https://dejanradmanovic.github.io/kargo/status.html"
        ),
    }
    .into())
}
