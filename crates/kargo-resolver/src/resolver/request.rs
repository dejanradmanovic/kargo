//! What one POM dependency contributes to the walk.
//!
//! The queue entry a dependency becomes, the two versions a request carries --
//! what was asked for and what resolution answered -- and the reading of a
//! single `<dependency>` element: its scope, its exclusions, and whether it
//! survives the ones it inherited.

use std::collections::HashSet;

use kargo_maven::pom::{Dependency, Pom};

/// One coordinate waiting to be resolved, with the context it inherited.
pub(super) struct QueueEntry {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub scope: String,
    pub depth: usize,
    pub parent_key: Option<String>,
    pub exclusions: HashSet<String>,
}

/// One dependency request, as the POM asked for it and as resolution answered.
#[derive(Debug, Clone)]
pub(super) struct Request {
    pub group: String,
    pub artifact: String,
    /// The version the POM asked for, before the lockfile had a say.
    pub declared: String,
    /// The version that will actually be visited.
    pub resolved: String,
}

impl Request {
    pub fn key(&self) -> String {
        format!("{}:{}", self.group, self.artifact)
    }

    /// Whether the lockfile answered with something other than what was asked.
    pub fn was_pinned(&self) -> bool {
        self.declared != self.resolved
    }
}

/// What one POM adds to the walk.
#[derive(Default)]
pub(super) struct Contribution {
    /// The dependencies to visit.
    pub entries: Vec<QueueEntry>,
    /// The requests the lockfile overrode, which are worth reporting.
    pub pinned: Vec<Request>,
}

impl QueueEntry {
    /// `group:artifact`, which is what "the same dependency" means here --
    /// version is what the walk is deciding.
    pub fn key(&self) -> String {
        format!("{}:{}", self.group, self.artifact)
    }

    pub fn coord_key(&self) -> String {
        format!("{}:{}:{}", self.group, self.artifact, self.version)
    }
}

/// The scope to treat a POM dependency as having: its own, the one
/// `dependencyManagement` supplies, or `compile`.
///
/// Management carries a scope as often as it carries a version, and reading
/// only the version puts test-only artifacts on the compile classpath: the
/// `netty-*` POMs declare `org.mockito:mockito-core` and
/// `com.google.code.gson:gson` with neither, and `netty-parent` manages both
/// as `test`.
pub(super) fn scope_for(dep: &Dependency, pom: &Pom) -> String {
    dep.scope
        .clone()
        .or_else(|| pom.managed(&dep.group_id, &dep.artifact_id)?.scope.clone())
        .unwrap_or_else(|| "compile".to_string())
}

/// Whether this entry's inherited exclusions cover the dependency, by
/// `group:artifact` or by the whole group.
pub(super) fn excluded(entry: &QueueEntry, dep: &Dependency) -> bool {
    entry
        .exclusions
        .contains(&format!("{}:{}", dep.group_id, dep.artifact_id))
        || entry.exclusions.contains(&dep.group_id)
}

/// Report a dependency left out of the graph for want of a version.
///
/// Dropping it silently is what made a short classpath undebuggable: the build
/// succeeds and the program fails at runtime, arbitrarily far from the POM that
/// could not be resolved.
pub(super) fn warn_dropped(entry: &QueueEntry, dep: &Dependency) {
    kargo_util::ui::status_warn(
        "Warning",
        &format!(
            "no version for {}:{} in {}; leaving it out of the graph",
            dep.group_id,
            dep.artifact_id,
            entry.coord_key()
        ),
    );
}

/// This entry's exclusions plus the ones the dependency declares, which apply
/// to everything below it.
pub(super) fn inherited_exclusions(entry: &QueueEntry, dep: &Dependency) -> HashSet<String> {
    let mut exclusions = entry.exclusions.clone();
    for excl in &dep.exclusions {
        match excl.artifact_id.as_ref() {
            Some(artifact) => exclusions.insert(format!("{}:{artifact}", excl.group_id)),
            None => exclusions.insert(excl.group_id.clone()),
        };
    }
    exclusions
}
