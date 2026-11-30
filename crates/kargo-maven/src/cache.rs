//! Project-local Maven cache management mirroring repository layout.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use kargo_util::fs::dir_size;

use crate::pom::{self, Pom};
use crate::repository::Repository;

/// `(group, artifact, version)`: what identifies one cached artifact.
pub type Coordinate = (String, String, String);

/// Project-local Maven artifact cache at `<project>/.kargo/dependencies/`.
#[derive(Debug, Clone)]
#[expect(
    clippy::module_name_repetitions,
    reason = "`Local` is the word that distinguishes this from the remote shared cache \
              `config::Cache` also describes. The only clippy-legal rename, `cache::Cache`, would \
              both drop that distinction and collide with `config::Cache` where a caller holds both."
)]
pub struct LocalCache {
    root: PathBuf,
}

impl LocalCache {
    /// Create a cache rooted at `project_root/.kargo/dependencies/`.
    pub fn new(project_root: &Path) -> Self {
        Self {
            root: project_root.join(".kargo").join("dependencies"),
        }
    }

    /// Create a cache from an already-resolved root path.
    pub fn from_root(root: PathBuf) -> Self {
        Self { root }
    }

    /// The root directory of this cache.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path within the cache for a given Maven coordinate.
    pub fn artifact_dir(&self, group: &str, artifact: &str, version: &str) -> PathBuf {
        self.root.join(group.replace('.', "/")).join(artifact).join(version)
    }

    /// Path to a specific file in the cache.
    fn artifact_path(&self, group: &str, artifact: &str, version: &str, filename: &str) -> PathBuf {
        self.artifact_dir(group, artifact, version).join(filename)
    }

    /// Check if a JAR is cached and return its path.
    pub fn get_jar(&self, group: &str, artifact: &str, version: &str, classifier: Option<&str>) -> Option<PathBuf> {
        let filename = match classifier {
            Some(c) => format!("{artifact}-{version}-{c}.jar"),
            None => format!("{artifact}-{version}.jar"),
        };
        let path = self.artifact_path(group, artifact, version, &filename);
        path.is_file().then_some(path)
    }

    /// Check if a POM is cached and parse it.
    pub fn get_pom(&self, group: &str, artifact: &str, version: &str) -> Option<Pom> {
        let filename = format!("{artifact}-{version}.pom");
        let path = self.artifact_path(group, artifact, version, &filename);
        if !path.is_file() {
            return None;
        }
        let content = fs::read_to_string(&path).ok()?;
        pom::parse(&content).ok()
    }

    /// Store artifact data in the cache, creating directories as needed.
    pub fn put(
        &self,
        group: &str,
        artifact: &str,
        version: &str,
        filename: &str,
        data: &[u8],
    ) -> miette::Result<PathBuf> {
        let dir = self.artifact_dir(group, artifact, version);
        fs::create_dir_all(&dir).map_err(kargo_util::errors::KargoError::Io)?;
        let path = dir.join(filename);
        fs::write(&path, data).map_err(kargo_util::errors::KargoError::Io)?;
        Ok(path)
    }

    /// Store a POM file in the cache.
    pub fn put_pom(&self, group: &str, artifact: &str, version: &str, pom_xml: &str) -> miette::Result<PathBuf> {
        let filename = format!("{artifact}-{version}.pom");
        self.put(group, artifact, version, &filename, pom_xml.as_bytes())
    }

    /// Store a JAR file in the cache.
    pub fn put_jar(
        &self,
        group: &str,
        artifact: &str,
        version: &str,
        classifier: Option<&str>,
        data: &[u8],
    ) -> miette::Result<PathBuf> {
        let filename = match classifier {
            Some(c) => format!("{artifact}-{version}-{c}.jar"),
            None => format!("{artifact}-{version}.jar"),
        };
        self.put(group, artifact, version, &filename, data)
    }

    /// Check whether the JAR for this coordinate exists in cache.
    pub fn has_artifact(&self, group: &str, artifact: &str, version: &str) -> bool {
        self.get_jar(group, artifact, version, None).is_some()
    }

    /// Fetch or download a POM, using cache when available.
    pub async fn fetch_pom(
        &self,
        client: &reqwest::Client,
        repo: &Repository,
        group: &str,
        artifact: &str,
        version: &str,
    ) -> miette::Result<Option<Pom>> {
        if let Some(pom) = self.get_pom(group, artifact, version) {
            return Ok(Some(pom));
        }

        let url = repo.pom_url(group, artifact, version);
        let xml = crate::download::text(client, repo, &url).await?;
        match xml {
            Some(content) => {
                self.put_pom(group, artifact, version, &content)?;
                let pom = pom::parse(&content)?;
                Ok(Some(pom))
            }
            None => Ok(None),
        }
    }

    /// Remove cached artifacts not present in the resolved set.
    ///
    /// `keep` contains `(group, artifact, version)` tuples of artifacts
    /// that should be retained. Everything else gets deleted.
    /// Returns the number of version directories removed.
    pub fn prune(&self, keep: &HashSet<Coordinate>) -> u32 {
        let mut removed = 0u32;
        if !self.root.is_dir() {
            return removed;
        }
        collect_version_dirs(&self.root, &self.root, keep, &mut removed);
        removed
    }

    /// Total size of the cache directory in bytes.
    pub fn size(&self) -> u64 {
        dir_size(&self.root)
    }
}

/// Walk the cache tree, pruning the version directories not in `keep`.
///
/// The layout is `<root>/<group-path>/<artifact>/<version>/`, so a directory
/// holding files is a version directory and the coordinate is read back from
/// its depth below the root.
fn collect_version_dirs(root: &Path, current: &Path, keep: &HashSet<Coordinate>, removed: &mut u32) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        if holds_a_file(&path) {
            if prune_version_dir(root, &path, keep) {
                *removed += 1;
            }
        } else {
            collect_version_dirs(root, &path, keep, removed);
            remove_if_empty(&path);
        }
    }
}

/// Remove one version directory unless something still resolves to it.
/// Returns whether it was removed.
///
/// A directory holding only a POM is left alone: the resolver caches POMs for
/// versions that lose "nearest wins", and those are harmless.
fn prune_version_dir(root: &Path, path: &Path, keep: &HashSet<Coordinate>) -> bool {
    let Some(coordinate) = reconstruct_coordinate(root, path) else {
        return false;
    };
    if keep.contains(&coordinate) || !holds_a_jar(path) {
        return false;
    }

    if let Err(e) = fs::remove_dir_all(path) {
        tracing::warn!("Failed to remove pruned cache artifact {}: {e}", path.display());
    }
    true
}

/// Whether the directory holds any file, which is what marks it as a version
/// directory rather than a group or artifact level above one.
fn holds_a_file(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().any(|e| e.path().is_file()))
        .unwrap_or(false)
}

fn holds_a_jar(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().is_some_and(|ext| ext == "jar"))
        })
        .unwrap_or(false)
}

/// Remove a group or artifact directory left empty by pruning its children.
///
/// A directory that cannot be read is treated as empty, which is what the
/// removal attempt then reports.
fn remove_if_empty(dir: &Path) {
    let empty = fs::read_dir(dir)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(true);
    if !empty {
        return;
    }

    if let Err(e) = fs::remove_dir(dir) {
        tracing::warn!("Failed to remove empty cache directory {}: {e}", dir.display());
    }
}

/// Reconstruct `(group, artifact, version)` from a cache path.
///
/// Path: `<root>/org/jetbrains/kotlin/kotlin-stdlib/2.3.0`
/// Result: `("org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0")`
fn reconstruct_coordinate(root: &Path, version_dir: &Path) -> Option<Coordinate> {
    let rel = version_dir.strip_prefix(root).ok()?;
    let components: Vec<_> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if components.len() < 3 {
        return None;
    }
    let version = components.last()?.clone();
    let artifact = components[components.len() - 2].clone();
    let group = components[..components.len() - 2].join(".");
    Some((group, artifact, version))
}
