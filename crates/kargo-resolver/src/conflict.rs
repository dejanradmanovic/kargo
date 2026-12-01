//! Dependency conflict detection and resolution reporting.

use std::fmt;

/// A report of all version conflicts encountered during resolution.
#[derive(Debug, Default)]
pub struct Report {
    /// Every conflict found, in the order resolution met them.
    pub conflicts: Vec<Conflict>,
}

/// A single version conflict where multiple versions of the same artifact
/// were requested but only one was resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Maven group id of the artifact two versions were asked for.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The version that lost.
    pub requested: String,
    /// The version resolution settled on.
    pub resolved: String,
    /// Why it won, e.g. that it was nearer the root.
    pub reason: String,
}

impl Report {
    /// An empty report.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one conflict, unless the same one is already on the report.
    ///
    /// A coordinate asked for at the same version by a dozen different POMs is
    /// one disagreement, not a dozen; before `--conflicts` reported anything
    /// at all (kargo#182) the repetition was invisible.
    pub fn add(&mut self, conflict: Conflict) {
        if self.conflicts.contains(&conflict) {
            return;
        }
        self.conflicts.push(conflict);
    }

    /// Whether resolution found nothing to report, which is the usual case
    /// and the one `kargo tree --conflicts` prints `none` for.
    pub fn is_empty(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// How many conflicts were found.
    pub fn len(&self) -> usize {
        self.conflicts.len()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.conflicts.is_empty() {
            return write!(f, "No version conflicts.");
        }
        writeln!(f, "Version conflicts ({}):", self.conflicts.len())?;
        for c in &self.conflicts {
            writeln!(
                f,
                "  {}:{} requested {} but resolved {} ({})",
                c.group, c.artifact, c.requested, c.resolved, c.reason
            )?;
        }
        Ok(())
    }
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {} -> {} ({})",
            self.group, self.artifact, self.requested, self.resolved, self.reason
        )
    }
}
