//! Maven artifact cache management, mirroring repository layout.
//!
//! One store per machine, with directories that can be searched but not
//! written to layered over it. A jar fetched for one checkout is then on hand
//! for the next, which is what `kargo fetch` is worth having for, while a
//! project that ships its own `.kargo/dependencies` -- the sample projects, a
//! CI cache restored into the workspace -- is still read from (kargo#189).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// Where artifacts are written, and the first place they are looked for.
    store: PathBuf,
    /// Searched after the store, never written to.
    overlays: Vec<PathBuf>,
    /// Whether the store is the one every checkout on the machine shares.
    machine_wide: bool,
}

impl LocalCache {
    /// The machine-wide store, with a project's own `.kargo/dependencies` laid
    /// over it for reading.
    ///
    /// This is what every command that resolves or builds uses. The project
    /// directory is an overlay rather than the store so that one download
    /// serves every checkout on the machine, while a project that already
    /// carries artifacts keeps working without re-fetching them.
    pub fn shared(project_root: &Path) -> Self {
        Self {
            store: shared_store(),
            overlays: vec![project_dependencies(project_root)],
            machine_wide: true,
        }
    }

    /// Create a cache rooted at `project_root/.kargo/dependencies/`, with no
    /// overlay and nothing machine-wide behind it.
    pub fn new(project_root: &Path) -> Self {
        Self::from_root(project_dependencies(project_root))
    }

    /// Create a cache from an already-resolved root path.
    pub fn from_root(root: PathBuf) -> Self {
        Self {
            store: root,
            overlays: Vec::new(),
            machine_wide: false,
        }
    }

    /// Whether this cache writes to the store every checkout on the machine
    /// shares.
    ///
    /// The one thing a caller has to know before deleting from it: what this
    /// project no longer needs is still another project's dependency, so a
    /// machine-wide store is never thinned out on one project's say-so.
    pub fn is_machine_wide(&self) -> bool {
        self.machine_wide
    }

    /// The directory this cache writes to.
    ///
    /// Not where a given artifact necessarily is: an overlay may hold it. Ask
    /// [`get_jar`](Self::get_jar) for that.
    pub fn root(&self) -> &Path {
        &self.store
    }

    /// Every directory a lookup consults, store first.
    ///
    /// What `--offline` has to report. "Not in the cache" is only actionable
    /// if the reader knows which directories were consulted, and since
    /// kargo#189 that is more than one -- naming only [`root`](Self::root)
    /// would omit the project's own `.kargo/dependencies`.
    pub fn search_roots(&self) -> Vec<&Path> {
        std::iter::once(self.store.as_path())
            .chain(self.overlays.iter().map(PathBuf::as_path))
            .collect()
    }

    /// The directories a lookup consults, for a message to a user.
    pub fn searched(&self) -> String {
        self.search_roots()
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Path within the store for a given Maven coordinate.
    pub fn artifact_dir(&self, group: &str, artifact: &str, version: &str) -> PathBuf {
        coordinate_dir(&self.store, group, artifact, version)
    }

    /// The first of the store and the overlays holding this file.
    fn find(&self, group: &str, artifact: &str, version: &str, filename: &str) -> Option<PathBuf> {
        std::iter::once(&self.store)
            .chain(&self.overlays)
            .map(|root| coordinate_dir(root, group, artifact, version).join(filename))
            .find(|path| path.is_file())
    }

    /// Check if a JAR is cached and return its path.
    pub fn get_jar(&self, group: &str, artifact: &str, version: &str, classifier: Option<&str>) -> Option<PathBuf> {
        let filename = match classifier {
            Some(c) => format!("{artifact}-{version}-{c}.jar"),
            None => format!("{artifact}-{version}.jar"),
        };
        self.find(group, artifact, version, &filename)
    }

    /// Check if a POM is cached and parse it.
    pub fn get_pom(&self, group: &str, artifact: &str, version: &str) -> Option<Pom> {
        let path = self.find(group, artifact, version, &format!("{artifact}-{version}.pom"))?;
        let content = fs::read_to_string(&path).ok()?;
        pom::parse(&content).ok()
    }

    /// Store artifact data in the cache, creating directories as needed.
    ///
    /// Lands through a temporary file and a rename. Since kargo#189 the store
    /// is machine-wide, so two checkouts can be building at the same moment
    /// and a reader of this path must never see a prefix of a jar.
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
        write_whole_or_not_at_all(&path, data)?;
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
    ///
    /// A machine-wide store is left alone and `0` returned: `keep` comes from
    /// one project's resolution, and everything outside it is some other
    /// checkout's dependency graph (kargo#189). Reclaiming that store is
    /// `kargo self clean`'s job, which empties it whole and because the user
    /// asked. Pruning to a keep set stays available for a cache that owns its
    /// store -- [`new`](Self::new) or [`from_root`](Self::from_root).
    pub fn prune(&self, keep: &HashSet<Coordinate>) -> u32 {
        let mut removed = 0u32;
        if self.machine_wide {
            tracing::debug!("not pruning the machine-wide store at {}", self.store.display());
            return removed;
        }
        if !self.store.is_dir() {
            return removed;
        }
        collect_version_dirs(&self.store, &self.store, keep, &mut removed);
        removed
    }

    /// Total size of the cache directory in bytes.
    pub fn size(&self) -> u64 {
        dir_size(&self.store)
    }
}

/// Write `data` to `path` via a temporary file in the same directory.
///
/// The rename is the point: a concurrent reader sees either the file that was
/// already there or the whole of the new one. Same directory, so the rename
/// stays within one filesystem; a name carrying the process id and a counter,
/// so two processes storing the same artifact cannot share a temporary.
///
/// Windows refuses to rename over a file another process holds open. The
/// destination already being a file of this length is that case rather than a
/// failure: a coordinate names one immutable artifact, so whoever won the race
/// wrote these same bytes.
fn write_whole_or_not_at_all(path: &Path, data: &[u8]) -> Result<(), kargo_util::errors::KargoError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let tmp = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&tmp, data).map_err(kargo_util::errors::KargoError::Io)?;

    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            let already_there = fs::metadata(path).is_ok_and(|m| m.len() == data.len() as u64);
            if already_there {
                tracing::debug!("{} was written by another process", path.display());
                return Ok(());
            }
            Err(kargo_util::errors::KargoError::Io(e))
        }
    }
}

/// The machine-wide artifact store, `~/.kargo/cache`.
///
/// Goes through `dirs_path`, so `KARGO_HOME` relocates it along with
/// everything else Kargo keeps.
pub fn shared_store() -> PathBuf {
    kargo_util::dirs_path().join("cache")
}

/// A project's own artifact directory.
fn project_dependencies(project_root: &Path) -> PathBuf {
    project_root.join(".kargo").join("dependencies")
}

/// `<root>/<group as path>/<artifact>/<version>`, the Maven layout.
fn coordinate_dir(root: &Path, group: &str, artifact: &str, version: &str) -> PathBuf {
    root.join(group.replace('.', "/")).join(artifact).join(version)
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
