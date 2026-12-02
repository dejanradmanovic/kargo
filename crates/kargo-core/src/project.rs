//! The project-local `.kargo/` directory and the metadata it holds.

use std::path::{Path, PathBuf};

/// The project-local metadata directory, `<project>/.kargo/`.
pub fn dir(project_dir: &Path) -> PathBuf {
    project_dir.join(".kargo")
}

/// One kind of metadata Kargo keeps beside a project.
///
/// `clean`, `cache clean` and `cache stats` each match exhaustively over this,
/// so a fourth kind cannot be added without all three deciding what to do with
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Metadata {
    /// Downloaded artifacts, overlaid on the machine-wide store.
    Dependencies,
    /// Build fingerprints, one subtree per target and profile.
    Fingerprints,
    /// Incremental compiler state, one subtree per target, profile and unit.
    Incremental,
}

impl Metadata {
    /// Every kind, in the order output lists them.
    pub const ALL: [Self; 3] = [Self::Dependencies, Self::Fingerprints, Self::Incremental];

    /// The subdirectory name under `.kargo/`.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Dependencies => "dependencies",
            Self::Fingerprints => "fingerprints",
            Self::Incremental => "incremental",
        }
    }

    /// Where this kind lives for `project_dir`.
    pub fn path(self, project_dir: &Path) -> PathBuf {
        dir(project_dir).join(self.dir_name())
    }
}
