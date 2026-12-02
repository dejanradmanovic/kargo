//! Operation: remove build artifacts and compiler metadata.

use std::path::{Path, PathBuf};

use kargo_core::project::Metadata;
use kargo_util::errors::KargoError;

/// Remove build artifacts and associated compiler metadata from the project.
///
/// If `variant` is provided (e.g. "jvm/dev" or "jvm/release"), only that
/// variant's build directory and incremental state are removed. Otherwise the
/// entire `build/` directory goes, along with `.kargo/fingerprints` and
/// `.kargo/incremental`, so the next build runs completely fresh.
///
/// # Errors
///
/// `KargoError::Fs` if a directory exists but cannot be removed. Nothing to
/// remove is a success with an empty result.
pub fn clean(project_dir: &Path, variant: Option<&str>) -> miette::Result<CleanResult> {
    if let Some(variant_name) = variant {
        return clean_variant(project_dir, variant_name);
    }

    let build_dir = project_dir.join("build");
    let metadata: Vec<PathBuf> = reclaimed()
        .map(|kind| kind.path(project_dir))
        .filter(|path| path.exists())
        .collect();

    if !build_dir.exists() && metadata.is_empty() {
        return Ok(CleanResult::NothingToClean);
    }

    if build_dir.exists() {
        std::fs::remove_dir_all(&build_dir).map_err(KargoError::Io)?;
    }
    for path in &metadata {
        remove_if_exists(path);
    }
    Ok(CleanResult::AllCleaned)
}

// A clean reclaims the output and what describes it; the downloaded artifacts are `cache clean`'s.
fn reclaimed() -> impl Iterator<Item = Metadata> {
    Metadata::ALL.into_iter().filter(|kind| match kind {
        Metadata::Fingerprints | Metadata::Incremental => true,
        Metadata::Dependencies => false,
    })
}

// The state names output this just removed, so the next build discards it unread either way.
fn clean_variant(project_dir: &Path, variant: &str) -> miette::Result<CleanResult> {
    let variant_dir = project_dir.join("build").join(variant);
    if !variant_dir.exists() {
        return Ok(CleanResult::VariantNotFound(variant.to_string()));
    }

    std::fs::remove_dir_all(&variant_dir).map_err(KargoError::Io)?;
    remove_if_exists(&Metadata::Incremental.path(project_dir).join(variant));
    Ok(CleanResult::VariantCleaned(variant.to_string()))
}

fn remove_if_exists(path: &Path) {
    if path.exists() {
        if let Err(e) = std::fs::remove_dir_all(path) {
            tracing::warn!("Failed to remove directory {}: {e}", path.display());
        }
    }
}

/// Result of a clean operation.
pub enum CleanResult {
    /// The whole `build/` directory went, and the metadata describing it.
    AllCleaned,
    /// One variant's directory went, named here.
    VariantCleaned(String),
    /// The variant asked for has no directory, so nothing was removed. A
    /// warning rather than an error: a clean that finds nothing has done
    /// what was asked.
    VariantNotFound(String),
    /// There was nothing to reclaim to begin with.
    NothingToClean,
}
