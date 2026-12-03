//! What the walk does when a coordinate is reached a second time, and which
//! version answers a request.
//!
//! A child module so that it still sees `Walk`'s private fields.

use kargo_maven::pom::{Dependency, Pom};

use crate::conflict::Conflict;

use super::super::broader_scope;
use super::super::request::{Override, QueueEntry, Request};
use super::Walk;

// These artifacts ship as one release and have to resolve as one.
// `kotlin-stdlib`, `-jdk7`, `-jdk8`, `-reflect`, `kotlin-test` and the rest are
// built together and read each other's internals: `kotlin-reflect` 2.3.21 loads
// a stdlib class 2.1.10 does not have. Mediating them independently therefore
// turns a resolution decision into a `ClassNotFoundException` at startup that
// the user has no way to attribute.
//
// Deliberately not `org.jetbrains.kotlinx`: coroutines and serialization are
// released on their own schedule and must keep their own versions.
const KOTLIN_RELEASE_GROUP: &str = "org.jetbrains.kotlin";

fn resolve_hard_pin(declared: &str) -> String {
    crate::version::Range::parse(declared)
        .and_then(|range| range.pinned().map(ToString::to_string))
        .unwrap_or_else(|| declared.to_string())
}

impl Walk<'_> {
    pub(super) fn already_nearer(&mut self, entry: &QueueEntry, key: &str) -> bool {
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

    // A nearer path decides the version; breadth decides the scope, or an
    // artifact a compile path needs stays off the compile classpath. The
    // subtree widens with it.
    pub(super) fn widen(&mut self, entry: &QueueEntry, key: &str) {
        let Some(node) = self.graph.find(key) else {
            return;
        };
        let Some(broader) = broader_scope(&self.graph.node(node).scope, &entry.scope) else {
            return;
        };

        self.graph.set_scope(node, broader.clone());
        self.link(entry, node);

        let settled = QueueEntry {
            group: entry.group.clone(),
            artifact: entry.artifact.clone(),
            version: self.graph.node(node).version.clone(),
            scope: broader,
            depth: entry.depth,
            parent_key: entry.parent_key.clone(),
            exclusions: entry.exclusions.clone(),
        };
        let contribution = self
            .poms
            .get(&settled.coord_key())
            .map(|pom| self.children(&settled, pom, key));

        for child in contribution.into_iter().flat_map(|c| c.entries) {
            self.queue.push_back(child);
        }
    }

    pub(super) fn version_for(&self, dep: &Dependency, pom: &Pom) -> Option<Request> {
        let declared = dep.version.clone().or_else(|| {
            pom.managed_version(&dep.group_id, &dep.artifact_id)
                .map(ToString::to_string)
        })?;
        if declared.is_empty() {
            return None;
        }
        let declared = resolve_hard_pin(&declared);

        let dep_key = format!("{}:{}", dep.group_id, dep.artifact_id);
        let (resolved, overridden) = self.answer(&dep_key, &dep.group_id, &declared);

        Some(Request {
            group: dep.group_id.clone(),
            artifact: dep.artifact_id.clone(),
            declared,
            resolved,
            overridden,
        })
    }

    // Three answers, in the precedence the body applies them:
    //
    // 1. The manifest. A coordinate the project declares keeps the version the
    //    project gave it -- including a Kotlin artifact, because an explicit
    //    declaration is the user overriding the alignment on purpose. That is
    //    the documented way out of rule 2, and it has to keep working.
    // 2. `package.kotlin`. Ahead of the lockfile deliberately: a pin written by
    //    a resolution that predates the alignment recorded the split versions,
    //    and preserving it would reproduce the crash faithfully rather than fix
    //    it.
    // 3. The lockfile, so an unrelated coordinate stays reproducible.
    fn answer(&self, dep_key: &str, group: &str, declared: &str) -> (String, Override) {
        if self.direct_keys.contains(dep_key) {
            return (declared.to_string(), Override::None);
        }
        if group == KOTLIN_RELEASE_GROUP && declared != self.kotlin {
            return (self.kotlin.clone(), Override::KotlinRelease);
        }
        match self.locked.get(dep_key) {
            Some(pinned) => (pinned.clone(), Override::Lockfile),
            None => (declared.to_string(), Override::None),
        }
    }
}
