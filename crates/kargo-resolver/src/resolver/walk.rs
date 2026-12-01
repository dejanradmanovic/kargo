//! The breadth-first walk that resolves a dependency graph.
//!
//! Breadth-first because Maven resolves "nearest wins": the shallowest
//! declaration of a coordinate decides its version, so the whole of one depth
//! must be settled before any of the next is considered. Each level's POMs are
//! fetched together, which is the only reason the walk is async.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use kargo_core::dependency::MavenCoordinate;
use kargo_maven::cache::LocalCache;
use kargo_maven::pom::effective::Source;
use kargo_maven::pom::{Dependency, Pom};
use kargo_maven::repository::Repository;
use reqwest::Client;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::conflict::{Conflict, Report};
use crate::graph::{DepEdge, Graph, ResolvedNode};

use super::propagate_scope;

/// How many POMs to fetch at once.
const MAX_CONCURRENT_FETCHES: usize = 8;

/// One coordinate waiting to be resolved, with the context it inherited.
struct QueueEntry {
    group: String,
    artifact: String,
    version: String,
    scope: String,
    depth: usize,
    parent_key: Option<String>,
    exclusions: HashSet<String>,
}

/// One dependency request, as the POM asked for it and as resolution answered.
#[derive(Debug, Clone)]
struct Request {
    group: String,
    artifact: String,
    /// The version the POM asked for, before the lockfile had a say.
    declared: String,
    /// The version that will actually be visited.
    resolved: String,
}

impl Request {
    fn key(&self) -> String {
        format!("{}:{}", self.group, self.artifact)
    }

    /// Whether the lockfile answered with something other than what was asked.
    fn was_pinned(&self) -> bool {
        self.declared != self.resolved
    }
}

/// What one POM adds to the walk.
#[derive(Default)]
struct Contribution {
    /// The dependencies to visit.
    entries: Vec<QueueEntry>,
    /// The requests the lockfile overrode, which are worth reporting.
    pinned: Vec<Request>,
}

impl QueueEntry {
    /// `group:artifact`, which is what "the same dependency" means here --
    /// version is what the walk is deciding.
    fn key(&self) -> String {
        format!("{}:{}", self.group, self.artifact)
    }

    fn coord_key(&self) -> String {
        format!("{}:{}:{}", self.group, self.artifact, self.version)
    }
}

/// Where POMs come from, and the limit on asking for them at once.
pub(super) struct Repos<'a> {
    pub(super) client: &'a Client,
    pub(super) repos: &'a [Repository],
    pub(super) cache: &'a LocalCache,
}

/// The walk's state: the graph being built and everything decided so far.
pub(super) struct Walk<'a> {
    graph: Graph,
    conflicts: Report,
    root: petgraph::graph::NodeIndex,
    queue: VecDeque<QueueEntry>,
    /// `group:artifact` -> the version chosen and the depth that chose it.
    resolved: HashMap<String, (String, usize)>,
    /// Every version asked for, which the caller reports as a conflict set.
    version_requests: HashMap<String, HashSet<String>>,
    poms: HashMap<String, Pom>,
    /// Coordinates declared by the manifest, whose version the lockfile
    /// must not override.
    direct_keys: HashSet<String>,
    locked: HashMap<String, String>,
    repos: Repos<'a>,
    semaphore: Arc<Semaphore>,
}

/// What a finished walk produced.
pub(super) struct Resolved {
    pub(super) graph: Graph,
    pub(super) conflicts: Report,
    pub(super) version_requests: HashMap<String, HashSet<String>>,
}

impl<'a> Walk<'a> {
    pub(super) fn new(root: ResolvedNode, locked: HashMap<String, String>, repos: Repos<'a>) -> Self {
        let mut graph = Graph::new();
        let root = graph.add_node(root);
        graph.set_root(root);

        Self {
            graph,
            conflicts: Report::new(),
            root,
            queue: VecDeque::new(),
            resolved: HashMap::new(),
            version_requests: HashMap::new(),
            poms: HashMap::new(),
            direct_keys: HashSet::new(),
            locked,
            repos,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_FETCHES)),
        }
    }

    /// Seed the walk with the manifest's own declarations, at depth 1.
    pub(super) fn seed(&mut self, direct: &[(MavenCoordinate, String)]) {
        for (coord, scope) in direct {
            self.direct_keys
                .insert(format!("{}:{}", coord.group_id, coord.artifact_id));
            self.queue.push_back(QueueEntry {
                group: coord.group_id.clone(),
                artifact: coord.artifact_id.clone(),
                version: coord.version.clone(),
                scope: scope.clone(),
                depth: 1,
                parent_key: None,
                exclusions: HashSet::new(),
            });
        }
    }

    /// Resolve until the queue empties.
    pub(super) async fn run(mut self) -> Resolved {
        while !self.queue.is_empty() {
            let level = self.drain_level();
            self.prefetch(&level).await;
            for entry in level {
                self.visit(entry);
            }
        }

        Resolved {
            graph: self.graph,
            conflicts: self.conflicts,
            version_requests: self.version_requests,
        }
    }

    /// Take every entry sharing the front entry's depth.
    fn drain_level(&mut self) -> Vec<QueueEntry> {
        let depth = self.queue.front().map_or(0, |e| e.depth);
        let mut level = Vec::new();
        while let Some(entry) = self.queue.pop_front() {
            if entry.depth != depth {
                self.queue.push_front(entry);
                break;
            }
            level.push(entry);
        }
        level
    }

    /// Fetch the level's POMs together, since each is an independent request.
    async fn prefetch(&mut self, level: &[QueueEntry]) {
        let wanted: HashSet<(String, String, String)> = level
            .iter()
            .filter(|e| !self.poms.contains_key(&e.coord_key()))
            .map(|e| (e.group.clone(), e.artifact.clone(), e.version.clone()))
            .collect();

        if wanted.is_empty() {
            return;
        }

        let mut tasks = JoinSet::new();
        for (group, artifact, version) in wanted {
            let client = self.repos.client.clone();
            let repos = self.repos.repos.to_vec();
            let cache_root = self.repos.cache.root().to_path_buf();
            let sem = self.semaphore.clone();
            tasks.spawn(async move {
                let _permit = sem.acquire().await;
                let cache = LocalCache::from_root(cache_root);
                let source = Source::new(&client, &repos, &cache);
                let pom = source.resolve(&group, &artifact, &version).await;
                (format!("{group}:{artifact}:{version}"), pom)
            });
        }

        while let Some(finished) = tasks.join_next().await {
            if let Ok((coord_key, Ok(Some(pom)))) = finished {
                self.poms.insert(coord_key, pom);
            }
        }
    }

    /// Settle one coordinate: record it, link it, and enqueue its dependencies.
    fn visit(&mut self, entry: QueueEntry) {
        let key = entry.key();
        self.version_requests
            .entry(key.clone())
            .or_default()
            .insert(entry.version.clone());

        if self.already_nearer(&entry, &key) {
            return;
        }

        self.resolved.insert(key.clone(), (entry.version.clone(), entry.depth));
        let node = self.graph.add_node(ResolvedNode {
            group: entry.group.clone(),
            artifact: entry.artifact.clone(),
            version: entry.version.clone(),
            scope: entry.scope.clone(),
        });
        self.link(&entry, node);

        // Computed while the POM borrow is alive, recorded after it ends.
        let contribution = self
            .poms
            .get(&entry.coord_key())
            .map(|pom| self.children(&entry, pom, &key));

        if let Some(contribution) = contribution {
            for pinned in contribution.pinned {
                self.record_pin(&pinned);
            }
            for child in contribution.entries {
                self.queue.push_back(child);
            }
        }
    }

    /// Note that the lockfile answered a request with a different version.
    ///
    /// Deferring to the lockfile is what keeps a build reproducible, but it
    /// also erased the disagreement `kargo tree --conflicts` exists to print:
    /// every request for a locked coordinate reached `visit` already rewritten
    /// to the pin, so there was never anything left to compare (kargo#182).
    fn record_pin(&mut self, pinned: &Request) {
        // Several POMs can ask for the same version of the same coordinate,
        // and the report should say so once.
        if !self
            .version_requests
            .entry(pinned.key())
            .or_default()
            .insert(pinned.declared.clone())
        {
            return;
        }

        self.conflicts.add(Conflict {
            group: pinned.group.clone(),
            artifact: pinned.artifact.clone(),
            requested: pinned.declared.clone(),
            resolved: pinned.resolved.clone(),
            reason: "pinned by Kargo.lock".to_string(),
        });
    }

    /// Whether a shallower or equal declaration already decided this
    /// coordinate. Maven's nearest-wins rule means it keeps its version, and a
    /// disagreement is reported rather than applied.
    fn already_nearer(&mut self, entry: &QueueEntry, key: &str) -> bool {
        let Some((chosen, chosen_depth)) = self.resolved.get(key) else {
            return false;
        };
        if *chosen_depth > entry.depth {
            return false;
        }

        if *chosen != entry.version {
            self.conflicts.add(Conflict {
                group: entry.group.clone(),
                artifact: entry.artifact.clone(),
                requested: entry.version.clone(),
                resolved: chosen.clone(),
                reason: format!("nearest wins (depth {} vs {})", chosen_depth, entry.depth),
            });
        }
        true
    }

    /// Hang the node off its parent, or off the root for a direct dependency.
    fn link(&mut self, entry: &QueueEntry, node: petgraph::graph::NodeIndex) {
        let edge = DepEdge {
            scope: entry.scope.clone(),
            optional: false,
        };
        let parent = match entry.parent_key.as_ref() {
            Some(parent_key) => match self.graph.find(parent_key) {
                Some(idx) => idx,
                None => return,
            },
            None => self.root,
        };
        self.graph.add_edge(parent, node, edge);
    }

    /// The dependencies a POM contributes, with this entry's exclusions and
    /// scope carried down, and the requests the lockfile answered differently.
    fn children(&self, entry: &QueueEntry, pom: &Pom, key: &str) -> Contribution {
        let mut contribution = Contribution::default();

        for dep in &pom.dependencies {
            let scope = scope_for(dep, pom);
            if dep.optional || matches!(scope.as_str(), "test" | "provided" | "system") || excluded(entry, dep) {
                continue;
            }

            let Some(request) = self.version_for(dep, pom) else {
                warn_dropped(entry, dep);
                continue;
            };

            if request.was_pinned() {
                contribution.pinned.push(request.clone());
            }

            contribution.entries.push(QueueEntry {
                group: dep.group_id.clone(),
                artifact: dep.artifact_id.clone(),
                version: request.resolved,
                scope: propagate_scope(&entry.scope, &scope),
                depth: entry.depth + 1,
                parent_key: Some(key.to_string()),
                exclusions: inherited_exclusions(entry, dep),
            });
        }

        contribution
    }

    /// The version to resolve a POM dependency at.
    ///
    /// The dependency's own version, or the one `dependencyManagement`
    /// supplies -- which, the POM being effective, covers what its parents
    /// manage and what its imported BOMs do. A transitive dependency then
    /// defers to the lockfile so a build stays reproducible; one the manifest
    /// declares does not, because the manifest is newer.
    fn version_for(&self, dep: &Dependency, pom: &Pom) -> Option<Request> {
        let declared = dep.version.clone().or_else(|| {
            pom.managed_version(&dep.group_id, &dep.artifact_id)
                .map(ToString::to_string)
        })?;
        if declared.is_empty() {
            return None;
        }

        let dep_key = format!("{}:{}", dep.group_id, dep.artifact_id);
        let resolved = if self.direct_keys.contains(&dep_key) {
            declared.clone()
        } else {
            self.locked.get(&dep_key).cloned().unwrap_or_else(|| declared.clone())
        };

        Some(Request {
            group: dep.group_id.clone(),
            artifact: dep.artifact_id.clone(),
            declared,
            resolved,
        })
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
fn scope_for(dep: &Dependency, pom: &Pom) -> String {
    dep.scope
        .clone()
        .or_else(|| pom.managed(&dep.group_id, &dep.artifact_id)?.scope.clone())
        .unwrap_or_else(|| "compile".to_string())
}

/// Whether this entry's inherited exclusions cover the dependency, by
/// `group:artifact` or by the whole group.
fn excluded(entry: &QueueEntry, dep: &Dependency) -> bool {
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
fn warn_dropped(entry: &QueueEntry, dep: &Dependency) {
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
fn inherited_exclusions(entry: &QueueEntry, dep: &Dependency) -> HashSet<String> {
    let mut exclusions = entry.exclusions.clone();
    for excl in &dep.exclusions {
        match excl.artifact_id.as_ref() {
            Some(artifact) => exclusions.insert(format!("{}:{artifact}", excl.group_id)),
            None => exclusions.insert(excl.group_id.clone()),
        };
    }
    exclusions
}
