//! Core dependency resolution: Maven's nearest-wins strategy over a
//! breadth-first walk of the dependency graph.
//!
//! This module is the entry point and the shapes it returns; [`walk`] is the
//! algorithm itself.

mod walk;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use kargo_core::dependency::{Dependency, MavenCoordinate};
use kargo_core::lockfile::Lockfile;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_maven::pom::Pom;
use kargo_maven::repository::MavenRepository;
use reqwest::Client;

use crate::conflict::ConflictReport;
use crate::graph::{DependencyGraph, ResolvedNode};

/// The output of dependency resolution.
pub struct ResolutionResult {
    /// The resolved dependency graph, rooted at the manifest's own package.
    pub graph: DependencyGraph,
    /// Coordinates that were requested at more than one version, with the
    /// version nearest-wins settled on.
    pub conflicts: ConflictReport,
    /// All resolved artifacts as flat coordinates for lockfile generation.
    pub artifacts: Vec<ResolvedArtifact>,
    /// All versions requested for each `group:artifact` during resolution.
    /// Artifacts with more than one entry were requested at multiple versions.
    pub version_requests: HashMap<String, HashSet<String>>,
}

/// A single resolved artifact with its source repository.
#[derive(Debug, Clone)]
pub struct ResolvedArtifact {
    /// Maven group id.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The version resolution settled on.
    pub version: String,
    /// `compile`, `test`, `ksp` or `kapt`: which classpaths it belongs on.
    pub scope: String,
    /// URL of the repository it was found in.
    pub source: String,
    /// Hex digest, once the artifact has been downloaded and hashed.
    pub checksum: Option<String>,
    /// Its own dependencies, as the lockfile records them.
    pub dependencies: Vec<ArtifactRef>,
}

/// A reference to a dependency within a resolved artifact.
#[derive(Debug, Clone)]
pub struct ArtifactRef {
    /// Maven group id.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The version resolution settled on.
    pub version: String,
}

/// Everything `resolve` needs to reach a repository.
///
/// Grouped because the four always travel together, and a resolution run
/// against a different client or cache than its lockfile came from would
/// produce a result nothing could reproduce.
pub struct Request<'a> {
    /// The manifest whose dependencies are being resolved.
    pub manifest: &'a Manifest,
    /// Repositories to search, in order.
    pub repos: &'a [MavenRepository],
    /// Where downloaded POMs and jars are read from and written to.
    pub cache: &'a LocalCache,
    /// The previous resolution, whose versions transitive dependencies keep
    /// unless a direct dependency moved. `None` resolves from scratch.
    pub lockfile: Option<&'a Lockfile>,
    /// The HTTP client every fetch shares.
    pub client: &'a Client,
}

/// Resolve all dependencies declared in a manifest.
///
/// Uses a breadth-first walk with Maven's "nearest wins" strategy: the
/// shallowest declaration of a coordinate decides its version.
pub async fn resolve(request: &Request<'_>) -> miette::Result<ResolutionResult> {
    let manifest = request.manifest;
    let direct = collect_direct_deps(manifest);

    let root = ResolvedNode {
        group: manifest.package.group.clone().unwrap_or_default(),
        artifact: manifest.package.name.clone(),
        version: manifest.package.version.clone(),
        scope: "compile".to_string(),
    };

    let mut walk = walk::Walk::new(
        root,
        reusable_locked_versions(&direct, request.lockfile),
        walk::Repos {
            client: request.client,
            repos: request.repos,
            cache: request.cache,
        },
    );
    walk.seed(&direct);
    let resolved = walk.run().await;

    Ok(ResolutionResult {
        artifacts: build_artifact_list(&resolved.graph, request.repos),
        graph: resolved.graph,
        conflicts: resolved.conflicts,
        version_requests: resolved.version_requests,
    })
}

/// Every dependency the manifest declares itself, with the scope its section
/// implies.
///
/// `ksp` and `kapt` are build-time only and are kept off the runtime
/// classpath downstream, which is why they carry their own scope rather than
/// `compile`.
fn collect_direct_deps(manifest: &Manifest) -> Vec<(MavenCoordinate, String)> {
    let mut direct = Vec::new();
    let mut take = |deps: &BTreeMap<String, Dependency>, scope: &str| {
        for (name, dep) in deps {
            if let Some(coord) = resolve_dep_coordinate(dep, name, manifest) {
                direct.push((coord, scope.to_string()));
            }
        }
    };

    take(&manifest.dependencies, "compile");
    take(&manifest.dev_dependencies, "test");
    for target in manifest.target.values() {
        take(&target.dependencies, "compile");
    }
    take(&manifest.ksp, "ksp");
    take(&manifest.kapt, "kapt");

    direct
}

/// The locked versions a transitive dependency may still be pinned to.
///
/// A direct dependency whose manifest version moved invalidates its whole
/// subtree, so those keys are dropped from the index rather than reused.
fn reusable_locked_versions(
    direct: &[(MavenCoordinate, String)],
    lockfile: Option<&Lockfile>,
) -> HashMap<String, String> {
    let stale = compute_stale_keys(direct, lockfile);
    build_lock_index(lockfile)
        .into_iter()
        .filter(|(key, _)| !stale.contains(key))
        .collect()
}

/// Resolve a `Dependency` enum to `MavenCoordinate`.
fn resolve_dep_coordinate(dep: &Dependency, _name: &str, manifest: &Manifest) -> Option<MavenCoordinate> {
    match dep {
        Dependency::Short(s) => MavenCoordinate::parse(s),
        Dependency::Detailed(d) => Some(MavenCoordinate {
            group_id: d.group.clone(),
            artifact_id: d.artifact.clone(),
            version: d.version.clone(),
        }),
        Dependency::Catalog(c) => {
            let catalog = manifest.catalog.as_ref()?;
            let lib = catalog.libraries.get(&c.catalog)?;
            let version = if let Some(ref vref) = lib.version_ref {
                catalog.versions.get(vref).cloned().unwrap_or_default()
            } else {
                lib.version.clone().unwrap_or_default()
            };
            Some(MavenCoordinate {
                group_id: lib.group.clone(),
                artifact_id: lib.artifact.clone(),
                version,
            })
        }
    }
}

/// Build a lookup from `group:artifact` to locked version.
fn build_lock_index(lockfile: Option<&Lockfile>) -> HashMap<String, String> {
    let mut index = HashMap::new();
    if let Some(lf) = lockfile {
        for pkg in &lf.package {
            index.insert(format!("{}:{}", pkg.group, pkg.name), pkg.version.clone());
        }
    }
    index
}

/// Identify all lockfile entries that are stale because a direct dependency changed.
///
/// Walks the lockfile's dependency graph starting from changed direct deps
/// to find their entire transitive subtree. These entries must be re-resolved
/// from POMs rather than pinned from the lockfile.
fn compute_stale_keys(direct_deps: &[(MavenCoordinate, String)], lockfile: Option<&Lockfile>) -> HashSet<String> {
    let mut stale = HashSet::new();
    let lf = match lockfile {
        Some(lf) => lf,
        None => return stale,
    };

    // Build adjacency list from lockfile
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for pkg in &lf.package {
        let key = format!("{}:{}", pkg.group, pkg.name);
        let deps: Vec<String> = pkg
            .dependencies
            .iter()
            .map(|d| format!("{}:{}", d.group, d.name))
            .collect();
        children.insert(key, deps);
    }

    // Find direct deps whose version changed vs lockfile
    let mut roots: Vec<String> = Vec::new();
    for (coord, _) in direct_deps {
        let key = format!("{}:{}", coord.group_id, coord.artifact_id);
        let locked_ver = lf.locked_version(&coord.group_id, &coord.artifact_id);
        match locked_ver {
            Some(v) if v == coord.version => {} // unchanged
            _ => roots.push(key),               // changed or new
        }
    }

    // BFS from changed roots to mark their subtrees stale
    let mut visit_queue: VecDeque<String> = roots.into_iter().collect();
    while let Some(key) = visit_queue.pop_front() {
        if !stale.insert(key.clone()) {
            continue;
        }
        if let Some(deps) = children.get(&key) {
            for dep in deps {
                if !stale.contains(dep) {
                    visit_queue.push_back(dep.clone());
                }
            }
        }
    }

    stale
}

/// Fetch a POM from the first repository that has it.
async fn fetch_pom_from_repos(
    client: &Client,
    repos: &[MavenRepository],
    cache: &LocalCache,
    group: &str,
    artifact: &str,
    version: &str,
) -> miette::Result<Option<Pom>> {
    // Check cache first
    if let Some(pom) = cache.get_pom(group, artifact, version) {
        return Ok(Some(pom));
    }

    for repo in repos {
        match cache.fetch_pom(client, repo, group, artifact, version).await? {
            Some(pom) => return Ok(Some(pom)),
            None => continue,
        }
    }

    Ok(None)
}

/// Maven scope propagation rules.
/// Processor scopes (`ksp`, `kapt`) propagate like `test`: all transitive
/// deps inherit the processor scope so they stay out of the runtime classpath.
fn propagate_scope(parent_scope: &str, dep_scope: &str) -> String {
    match (parent_scope, dep_scope) {
        ("compile", "compile") => "compile",
        ("compile", "runtime") => "runtime",
        ("runtime", "compile") => "runtime",
        ("runtime", "runtime") => "runtime",
        ("test", _) => "test",
        (_, "test") => "test",
        ("ksp", _) => "ksp",
        ("kapt", _) => "kapt",
        (_, "provided") => "provided",
        _ => "compile",
    }
    .to_string()
}

/// Build a flat list of resolved artifacts from the graph.
fn build_artifact_list(graph: &DependencyGraph, repos: &[MavenRepository]) -> Vec<ResolvedArtifact> {
    let mut artifacts = Vec::new();
    for node in graph.all_nodes() {
        let source = repos.first().map(|r| r.url.clone()).unwrap_or_default();

        let node_idx = match graph.find(&node.key()) {
            Some(idx) => idx,
            None => continue,
        };
        let deps: Vec<ArtifactRef> = graph
            .dependencies_of(node_idx)
            .iter()
            .map(|(idx, _)| {
                let child = graph.node(*idx);
                ArtifactRef {
                    group: child.group.clone(),
                    artifact: child.artifact.clone(),
                    version: child.version.clone(),
                }
            })
            .collect();

        artifacts.push(ResolvedArtifact {
            group: node.group.clone(),
            artifact: node.artifact.clone(),
            version: node.version.clone(),
            scope: node.scope.clone(),
            source,
            checksum: None,
            dependencies: deps,
        });
    }

    artifacts.sort_by(|a, b| (&a.group, &a.artifact).cmp(&(&b.group, &b.artifact)));
    artifacts
}

/// Build the list of repositories from a manifest, always including Maven Central.
pub fn build_repos(manifest: &Manifest) -> Vec<MavenRepository> {
    let mut repos = Vec::new();
    for (name, entry) in &manifest.repositories {
        repos.push(MavenRepository::from_entry(name, entry));
    }
    if repos.is_empty() || !repos.iter().any(|r| r.url.contains("repo.maven.apache.org")) {
        repos.push(MavenRepository::maven_central());
    }
    repos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_propagation() {
        assert_eq!(propagate_scope("compile", "compile"), "compile");
        assert_eq!(propagate_scope("compile", "runtime"), "runtime");
        assert_eq!(propagate_scope("runtime", "compile"), "runtime");
        assert_eq!(propagate_scope("test", "compile"), "test");
        assert_eq!(propagate_scope("compile", "provided"), "provided");
    }

    #[test]
    fn resolve_short_dep() {
        let dep = Dependency::Short("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0".to_string());
        let manifest = Manifest::parse_toml(
            r#"
[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
"#,
        )
        .unwrap();
        let coord = resolve_dep_coordinate(&dep, "coroutines", &manifest).unwrap();
        assert_eq!(coord.group_id, "org.jetbrains.kotlinx");
        assert_eq!(coord.artifact_id, "kotlinx-coroutines-core");
        assert_eq!(coord.version, "1.8.0");
    }

    #[test]
    fn lock_index_lookup() {
        let lockfile = Lockfile {
            package: vec![kargo_core::lockfile::LockedPackage {
                name: "kotlinx-coroutines-core".to_string(),
                group: "org.jetbrains.kotlinx".to_string(),
                version: "1.8.0".to_string(),
                checksum: None,
                source: None,
                scope: None,
                targets: vec![],
                dependencies: vec![],
            }],
        };
        let idx = build_lock_index(Some(&lockfile));
        assert_eq!(
            idx.get("org.jetbrains.kotlinx:kotlinx-coroutines-core"),
            Some(&"1.8.0".to_string())
        );
    }

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the test manifest is valid TOML")
    }

    fn locked(
        group: &str,
        name: &str,
        version: &str,
        deps: &[(&str, &str, &str)],
    ) -> kargo_core::lockfile::LockedPackage {
        kargo_core::lockfile::LockedPackage {
            name: name.to_string(),
            group: group.to_string(),
            version: version.to_string(),
            checksum: None,
            source: None,
            scope: None,
            targets: vec![],
            dependencies: deps
                .iter()
                .map(|(g, a, v)| kargo_core::lockfile::LockedDependencyRef {
                    group: g.to_string(),
                    name: a.to_string(),
                    version: v.to_string(),
                })
                .collect(),
        }
    }

    fn coord(group: &str, artifact: &str, version: &str) -> MavenCoordinate {
        MavenCoordinate {
            group_id: group.to_string(),
            artifact_id: artifact.to_string(),
            version: version.to_string(),
        }
    }

    #[test]
    fn a_detailed_dependency_resolves_to_its_three_fields() {
        let dep = Dependency::Detailed(kargo_core::dependency::DetailedDependency {
            group: "com.example".to_string(),
            artifact: "lib".to_string(),
            version: "1.2.3".to_string(),
            scope: None,
            optional: false,
            exclusions: vec![],
            classifier: None,
        });

        let resolved = resolve_dep_coordinate(&dep, "lib", &manifest("")).expect("a full coordinate");

        assert_eq!(resolved.group_id, "com.example");
        assert_eq!(resolved.artifact_id, "lib");
        assert_eq!(resolved.version, "1.2.3");
    }

    #[test]
    fn a_malformed_short_dependency_resolves_to_nothing() {
        let dep = Dependency::Short("not-a-coordinate".to_string());

        assert!(
            resolve_dep_coordinate(&dep, "broken", &manifest("")).is_none(),
            "a coordinate that cannot be parsed is skipped, not guessed at"
        );
    }

    #[test]
    fn a_catalog_dependency_takes_its_version_from_the_catalog() {
        let m = manifest(
            "\n[catalog.versions]\ncoroutines = \"1.8.0\"\n\
             \n[catalog.libraries.coroutines]\n\
             group = \"org.jetbrains.kotlinx\"\n\
             artifact = \"kotlinx-coroutines-core\"\n\
             version.ref = \"coroutines\"\n",
        );
        let dep = Dependency::Catalog(kargo_core::dependency::CatalogDependency {
            catalog: "coroutines".to_string(),
            bundle: false,
        });

        let resolved = resolve_dep_coordinate(&dep, "coroutines", &m).expect("the catalog entry");

        assert_eq!(resolved.artifact_id, "kotlinx-coroutines-core");
        assert_eq!(
            resolved.version, "1.8.0",
            "a version-ref is the whole point of a catalog: one place to bump"
        );
    }

    #[test]
    fn a_catalog_dependency_can_carry_its_own_version() {
        let m = manifest(
            "\n[catalog.libraries.lib]\n\
             group = \"com.example\"\nartifact = \"lib\"\nversion = \"2.0.0\"\n",
        );
        let dep = Dependency::Catalog(kargo_core::dependency::CatalogDependency {
            catalog: "lib".to_string(),
            bundle: false,
        });

        let resolved = resolve_dep_coordinate(&dep, "lib", &m).expect("the catalog entry");

        assert_eq!(resolved.version, "2.0.0");
    }

    #[test]
    fn a_catalog_reference_with_no_catalog_resolves_to_nothing() {
        let dep = Dependency::Catalog(kargo_core::dependency::CatalogDependency {
            catalog: "missing".to_string(),
            bundle: false,
        });

        assert!(
            resolve_dep_coordinate(&dep, "missing", &manifest("")).is_none(),
            "there is no version to resolve, and defaulting to one would pin the wrong artifact"
        );
    }

    #[test]
    fn a_catalog_reference_to_an_unknown_library_resolves_to_nothing() {
        let m = manifest(
            "\n[catalog.libraries.known]\n\
             group = \"com.example\"\nartifact = \"known\"\nversion = \"1.0.0\"\n",
        );
        let dep = Dependency::Catalog(kargo_core::dependency::CatalogDependency {
            catalog: "unknown".to_string(),
            bundle: false,
        });

        assert!(resolve_dep_coordinate(&dep, "unknown", &m).is_none());
    }

    #[test]
    fn a_version_ref_pointing_nowhere_resolves_to_an_empty_version() {
        let m = manifest(
            "\n[catalog.libraries.lib]\n\
             group = \"com.example\"\nartifact = \"lib\"\nversion.ref = \"absent\"\n",
        );
        let dep = Dependency::Catalog(kargo_core::dependency::CatalogDependency {
            catalog: "lib".to_string(),
            bundle: false,
        });

        let resolved = resolve_dep_coordinate(&dep, "lib", &m).expect("the library exists");

        assert_eq!(
            resolved.version, "",
            "a dangling version-ref yields no version rather than a wrong one"
        );
    }

    #[test]
    fn the_annotation_processor_scopes_win_over_their_children() {
        assert_eq!(propagate_scope("ksp", "compile"), "ksp");
        assert_eq!(propagate_scope("kapt", "runtime"), "kapt");
    }

    #[test]
    fn a_test_dependency_stays_test_in_either_position() {
        assert_eq!(propagate_scope("test", "runtime"), "test");
        assert_eq!(
            propagate_scope("compile", "test"),
            "test",
            "a test dependency of a compile dependency is not on the main classpath"
        );
    }

    #[test]
    fn an_unrecognised_scope_pair_falls_back_to_compile() {
        assert_eq!(propagate_scope("system", "import"), "compile");
    }

    #[test]
    fn nothing_is_stale_without_a_lockfile() {
        let stale = compute_stale_keys(&[(coord("com.example", "lib", "2.0.0"), "compile".into())], None);

        assert!(stale.is_empty(), "with nothing pinned there is nothing to invalidate");
    }

    #[test]
    fn a_direct_dependency_at_its_locked_version_is_not_stale() {
        let lockfile = Lockfile {
            package: vec![locked("com.example", "lib", "1.0.0", &[])],
        };

        let stale = compute_stale_keys(
            &[(coord("com.example", "lib", "1.0.0"), "compile".into())],
            Some(&lockfile),
        );

        assert!(
            stale.is_empty(),
            "an unchanged dependency can be pinned straight from the lockfile"
        );
    }

    #[test]
    fn a_changed_direct_dependency_invalidates_its_whole_subtree() {
        let lockfile = Lockfile {
            package: vec![
                locked("com.example", "lib", "1.0.0", &[("com.example", "mid", "1.0.0")]),
                locked("com.example", "mid", "1.0.0", &[("com.example", "leaf", "1.0.0")]),
                locked("com.example", "leaf", "1.0.0", &[]),
                locked("com.example", "unrelated", "1.0.0", &[]),
            ],
        };

        let stale = compute_stale_keys(
            &[(coord("com.example", "lib", "2.0.0"), "compile".into())],
            Some(&lockfile),
        );

        assert!(stale.contains("com.example:lib"), "{stale:?}");
        assert!(
            stale.contains("com.example:mid") && stale.contains("com.example:leaf"),
            "bumping a dependency can change what it pulls in, so the subtree \
             has to be re-resolved from POMs: {stale:?}"
        );
        assert!(
            !stale.contains("com.example:unrelated"),
            "re-resolving the whole graph would throw away the lockfile's value: {stale:?}"
        );
    }

    #[test]
    fn a_dependency_absent_from_the_lockfile_is_stale() {
        let lockfile = Lockfile {
            package: vec![locked("com.example", "other", "1.0.0", &[])],
        };

        let stale = compute_stale_keys(
            &[(coord("com.example", "new", "1.0.0"), "compile".into())],
            Some(&lockfile),
        );

        assert!(
            stale.contains("com.example:new"),
            "a newly declared dependency has nothing pinned to trust: {stale:?}"
        );
    }

    #[test]
    fn a_cycle_in_the_locked_graph_does_not_hang_the_walk() {
        let lockfile = Lockfile {
            package: vec![
                locked("com.example", "a", "1.0.0", &[("com.example", "b", "1.0.0")]),
                locked("com.example", "b", "1.0.0", &[("com.example", "a", "1.0.0")]),
            ],
        };

        let stale = compute_stale_keys(
            &[(coord("com.example", "a", "2.0.0"), "compile".into())],
            Some(&lockfile),
        );

        assert!(stale.contains("com.example:a") && stale.contains("com.example:b"));
    }
}
