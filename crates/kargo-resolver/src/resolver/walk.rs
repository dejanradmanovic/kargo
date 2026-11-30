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
use kargo_maven::pom::Pom;
use kargo_maven::repository::MavenRepository;
use reqwest::Client;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::conflict::{ConflictReport, VersionConflict};
use crate::graph::{DepEdge, DependencyGraph, ResolvedNode};

use super::{fetch_pom_from_repos, propagate_scope};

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
    pub(super) repos: &'a [MavenRepository],
    pub(super) cache: &'a LocalCache,
}

/// The walk's state: the graph being built and everything decided so far.
pub(super) struct Walk<'a> {
    graph: DependencyGraph,
    conflicts: ConflictReport,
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
    pub(super) graph: DependencyGraph,
    pub(super) conflicts: ConflictReport,
    pub(super) version_requests: HashMap<String, HashSet<String>>,
}

impl<'a> Walk<'a> {
    pub(super) fn new(root: ResolvedNode, locked: HashMap<String, String>, repos: Repos<'a>) -> Self {
        let mut graph = DependencyGraph::new();
        let root = graph.add_node(root);
        graph.set_root(root);

        Self {
            graph,
            conflicts: ConflictReport::new(),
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
                let pom = fetch_pom_from_repos(&client, &repos, &cache, &group, &artifact, &version).await;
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

        if let Some(mut pom) = self.poms.get(&entry.coord_key()).cloned() {
            pom.resolve_properties();
            for child in self.children(&entry, &pom, &key) {
                self.queue.push_back(child);
            }
        }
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
            self.conflicts.add(VersionConflict {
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
    /// scope carried down.
    fn children(&self, entry: &QueueEntry, pom: &Pom, key: &str) -> Vec<QueueEntry> {
        let mut children = Vec::new();
        for dep in &pom.dependencies {
            let scope = dep.scope.as_deref().unwrap_or("compile");
            if dep.optional || matches!(scope, "test" | "provided" | "system") {
                continue;
            }

            let dep_key = format!("{}:{}", dep.group_id, dep.artifact_id);
            if entry.exclusions.contains(&dep_key) || entry.exclusions.contains(&dep.group_id) {
                continue;
            }

            let Some(version) = self.version_for(dep, pom, &dep_key) else {
                continue;
            };

            children.push(QueueEntry {
                group: dep.group_id.clone(),
                artifact: dep.artifact_id.clone(),
                version,
                scope: propagate_scope(&entry.scope, scope),
                depth: entry.depth + 1,
                parent_key: Some(key.to_string()),
                exclusions: inherited_exclusions(entry, dep),
            });
        }
        children
    }

    /// The version to resolve a POM dependency at.
    ///
    /// The POM's own version, or its `dependencyManagement` entry. A transitive
    /// dependency then defers to the lockfile so a build stays reproducible;
    /// one the manifest declares does not, because the manifest is newer.
    fn version_for(&self, dep: &kargo_maven::pom::PomDependency, pom: &Pom, dep_key: &str) -> Option<String> {
        let declared = dep.version.clone().or_else(|| {
            pom.managed_version(&dep.group_id, &dep.artifact_id)
                .map(ToString::to_string)
        })?;
        if declared.is_empty() {
            return None;
        }

        if self.direct_keys.contains(dep_key) {
            return Some(declared);
        }
        Some(self.locked.get(dep_key).cloned().unwrap_or(declared))
    }
}

/// This entry's exclusions plus the ones the dependency declares, which apply
/// to everything below it.
fn inherited_exclusions(entry: &QueueEntry, dep: &kargo_maven::pom::PomDependency) -> HashSet<String> {
    let mut exclusions = entry.exclusions.clone();
    for excl in &dep.exclusions {
        match excl.artifact_id.as_ref() {
            Some(artifact) => exclusions.insert(format!("{}:{artifact}", excl.group_id)),
            None => exclusions.insert(excl.group_id.clone()),
        };
    }
    exclusions
}
