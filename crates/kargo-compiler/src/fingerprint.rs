//! Build fingerprinting for incremental compilation decisions.
//!
//! Two-tier strategy:
//! 1. **Fast mtime check** — compare the newest source file's modification time
//!    against a stored timestamp. If nothing is newer, skip the expensive hash.
//! 2. **Full SHA-256 hash** — deterministic hash of all compilation inputs
//!    (source contents, dependency versions, compiler args, Kotlin version, profile).
//!
//! Fingerprint data is stored under `.kargo/fingerprints/` (project-level) so
//! that the `build/` directory contains only compilation output.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::unit::CompilationUnit;

/// A computed build fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    /// Hex SHA-256 over every input that affects the output. Equal digests mean nothing needs
    /// recompiling.
    pub hash: String,
}

/// Derive the fingerprint storage directory for a given project, target, and profile.
///
/// Layout: `<project>/.kargo/fingerprints/<target>/<profile>/`
pub fn storage_dir(project_dir: &Path, target: &str, profile: &str) -> PathBuf {
    project_dir
        .join(".kargo")
        .join("fingerprints")
        .join(target)
        .join(profile)
}

/// Compute a fingerprint for a compilation unit.
pub fn compute(unit: &CompilationUnit, kotlin_version: &str) -> Fingerprint {
    let mut hasher = Sha256::new();

    hash_settings(&mut hasher, unit, kotlin_version);

    let mut all_sources = unit.all_sources();
    all_sources.sort();
    for src in &all_sources {
        if let Ok(content) = std::fs::read(src) {
            hasher.update(b"src:");
            hasher.update(src.to_string_lossy().as_bytes());
            hasher.update(b":");
            let file_hash = Sha256::digest(&content);
            hasher.update(format!("{file_hash:x}").as_bytes());
            hasher.update(b"\n");
        }
    }

    hash_processor_jars(&mut hasher, unit);

    let result = hasher.finalize();
    Fingerprint {
        hash: format!("{result:x}"),
    }
}

/// Hash of every input to [`compute`] except the source file contents.
///
/// This is what lets the mtime fast path in
/// [`incremental::check`](crate::incremental::check) notice a change that
/// leaves every source file untouched — a Kotlin upgrade, or compiler args
/// edited in `Kargo.toml`. Neither the manifest nor the toolchain is covered by
/// [`max_mtime`], so without this the fast path would skip a build that is
/// genuinely out of date.
///
/// Cheap for the ordinary unit: it reads no sources, only the unit's own
/// settings and the names already on its classpath. A classpath *directory* is
/// the one entry it opens — see [`classpath_entry`].
pub fn settings_hash(unit: &CompilationUnit, kotlin_version: &str) -> String {
    let mut hasher = Sha256::new();
    hash_settings(&mut hasher, unit, kotlin_version);
    hash_processor_jars(&mut hasher, unit);
    format!("{:x}", hasher.finalize())
}

/// Hash of the resource files that go into a unit's jar beside its classes.
///
/// Deliberately not part of [`compute`]: nothing under a resource directory
/// reaches the compiler, so folding resources into the compile fingerprint
/// would recompile a whole source set to repackage a one-line config edit.
/// Packaging compares this on its own, which is what lets a resource-only
/// change rebuild the jar without invoking the compiler at all (kargo#217).
///
/// The roots are hashed by content and in sorted order, because what ends up
/// in the jar is their contents merged into one staged directory — which root
/// a file came from, and in what order they were discovered, does not show up
/// there.
pub fn resources_hash(unit: &CompilationUnit) -> String {
    let mut digests: Vec<String> = unit.resource_dirs.iter().map(|dir| dir_digest(dir)).collect();
    digests.sort();

    let mut hasher = Sha256::new();
    for digest in &digests {
        hasher.update(b"res:");
        hasher.update(digest.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// The settings half of a fingerprint: everything but sources and processors.
///
/// Shared with [`compute`] so the two cannot disagree about what a setting is.
/// The byte sequence is written in the order `compute` has always written it, so
/// changing this would invalidate every stored fingerprint.
fn hash_settings(hasher: &mut Sha256, unit: &CompilationUnit, kotlin_version: &str) {
    hasher.update(b"unit:");
    hasher.update(unit.name.as_bytes());
    hasher.update(b"\n");

    hasher.update(b"kotlin:");
    hasher.update(kotlin_version.as_bytes());
    hasher.update(b"\n");

    hasher.update(b"target:");
    hasher.update(unit.target.kebab_name().as_bytes());
    hasher.update(b"\n");

    hasher.update(b"test:");
    hasher.update(if unit.is_test {
        "true".as_bytes()
    } else {
        "false".as_bytes()
    });
    hasher.update(b"\n");

    for arg in &unit.compiler_args {
        hasher.update(b"arg:");
        hasher.update(arg.as_bytes());
        hasher.update(b"\n");
    }

    let mut cp: Vec<String> = unit
        .classpath
        .iter()
        .filter_map(|p| classpath_entry(p.as_path()))
        .collect();
    cp.sort();
    for entry in &cp {
        hasher.update(b"cp:");
        hasher.update(entry.as_bytes());
        hasher.update(b"\n");
    }
}

/// How one classpath entry identifies itself to a fingerprint.
///
/// A JAR answers with its file name alone. A resolved dependency carries its
/// version there, so the name stands in for the bytes, and hashing every JAR on
/// the classpath would cost more than the staleness it caught.
///
/// A directory cannot: `build/<target>/<profile>/classes` and the
/// `generated/*/classes` trees are written by this same build and named by a
/// constant, so the name says nothing about what a unit compiled against. The
/// test unit compiles against the main output *by directory*, so with the name
/// alone an edit to main left the test unit's settings hash untouched and the
/// stale test classes ran against the new main output — a JVM linkage error
/// where a compile error was the answer (kargo#216).
fn classpath_entry(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_string();
    if path.is_dir() {
        return Some(format!("{name}:{}", dir_digest(path)));
    }
    Some(name)
}

/// A digest over everything a classpath directory holds: every file's path
/// relative to the directory, paired with the hash of its bytes.
///
/// Contents rather than mtimes, so that restoring a unit's output from the
/// build cache — which rewrites every file — leaves the digest where it was.
fn dir_digest(dir: &Path) -> String {
    let mut files = Vec::new();
    collect_digests(dir, dir, &mut files);
    files.sort();

    let mut hasher = Sha256::new();
    for file in &files {
        hasher.update(file.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// Digest every file under `dir`, named relative to `root` and with `/`
/// separators, so that the same output tree hashes the same whatever absolute
/// path it sits at and whichever platform wrote it.
fn collect_digests(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_digests(root, &path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(format!("{name}:{:x}", Sha256::digest(&bytes)));
        }
    }
}

/// Processor JAR names — changing a processor version triggers a rebuild.
fn hash_processor_jars(hasher: &mut Sha256, unit: &CompilationUnit) {
    let mut proc_jars: Vec<String> = unit
        .processor_jars
        .iter()
        .filter_map(|p| p.file_name().map(|f| f.to_string_lossy().to_string()))
        .collect();
    proc_jars.sort();
    for jar in &proc_jars {
        hasher.update(b"proc:");
        hasher.update(jar.as_bytes());
        hasher.update(b"\n");
    }
}

/// Compute the maximum modification time across all source files in a unit.
/// Returns nanoseconds since the epoch, or 0 if no files have metadata.
pub fn max_mtime(unit: &CompilationUnit) -> u64 {
    let mut max = 0u64;
    for src in &unit.sources {
        if let Ok(meta) = std::fs::metadata(src) {
            if let Ok(modified) = meta.modified() {
                let nanos = modified
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                if nanos > max {
                    max = nanos;
                }
            }
        }
    }
    for dir in &unit.generated_sources {
        max = max.max(dir_max_mtime(dir));
    }
    max
}

fn dir_max_mtime(dir: &Path) -> u64 {
    let mut max = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            max = max.max(dir_max_mtime(&path));
        } else if let Ok(meta) = path.metadata() {
            if let Ok(modified) = meta.modified() {
                let nanos = modified
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                max = max.max(nanos);
            }
        }
    }
    max
}

/// Path where the mtime marker is stored for a given unit.
fn mtime_path(fp_dir: &Path, unit_name: &str) -> PathBuf {
    fp_dir.join(format!("{unit_name}.mtime"))
}

/// Load the previously stored mtime and source count for a unit.
pub fn load_mtime(fp_dir: &Path, unit_name: &str) -> Option<(u64, usize)> {
    let path = mtime_path(fp_dir, unit_name);
    let content = std::fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    if let Some((mtime_str, count_str)) = trimmed.split_once(' ') {
        let mtime = mtime_str.parse().ok()?;
        let count = count_str.parse().ok()?;
        Some((mtime, count))
    } else {
        // Backward compat: old markers without a count
        let mtime = trimmed.parse().ok()?;
        Some((mtime, 0))
    }
}

/// Save the mtime marker and source count after a successful compilation.
pub fn save_mtime(fp_dir: &Path, unit_name: &str, mtime: u64, source_count: usize) -> miette::Result<()> {
    let path = mtime_path(fp_dir, unit_name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(kargo_util::errors::KargoError::Io)?;
    }
    std::fs::write(&path, format!("{mtime} {source_count}")).map_err(|e| {
        kargo_util::errors::KargoError::Fs {
            message: format!("Failed to write mtime marker: {e}"),
        }
        .into()
    })
}

/// Path where one of a unit's named hash markers is stored.
///
/// A file per kind rather than more fields in the mtime marker, so that a
/// marker written by an older Kargo keeps parsing.
fn marker_path(fp_dir: &Path, unit_name: &str, kind: &str) -> PathBuf {
    fp_dir.join(format!("{unit_name}.{kind}"))
}

/// Load one of a unit's hash markers.
///
/// `None` when nothing wrote it — a unit built before the marker existed, or a
/// cleaned `.kargo/`. Every caller reads that as "may be stale", which costs
/// one redundant build rather than trusting a hash nobody stored.
fn load_marker(fp_dir: &Path, unit_name: &str, kind: &str) -> Option<String> {
    let content = std::fs::read_to_string(marker_path(fp_dir, unit_name, kind)).ok()?;
    let trimmed = content.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Save one of a unit's hash markers, creating the directory it belongs in.
fn save_marker(fp_dir: &Path, unit_name: &str, kind: &str, hash: &str) -> miette::Result<()> {
    let path = marker_path(fp_dir, unit_name, kind);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(kargo_util::errors::KargoError::Io)?;
    }
    std::fs::write(&path, hash).map_err(|e| {
        kargo_util::errors::KargoError::Fs {
            message: format!("Failed to write {kind} marker: {e}"),
        }
        .into()
    })
}

/// Load the settings hash stored after the last successful compilation.
///
/// `None` for a unit built before this marker existed, which sends
/// [`incremental::check`](crate::incremental::check) down the slow path once.
pub fn load_settings(fp_dir: &Path, unit_name: &str) -> Option<String> {
    load_marker(fp_dir, unit_name, "settings")
}

/// Save the settings hash after a successful compilation.
pub fn save_settings(fp_dir: &Path, unit_name: &str, hash: &str) -> miette::Result<()> {
    save_marker(fp_dir, unit_name, "settings", hash)
}

/// Load the resources hash the unit's jar was last packaged from.
pub fn load_resources(fp_dir: &Path, unit_name: &str) -> Option<String> {
    load_marker(fp_dir, unit_name, "resources")
}

/// Save the resources hash a jar was just packaged from.
pub fn save_resources(fp_dir: &Path, unit_name: &str, hash: &str) -> miette::Result<()> {
    save_marker(fp_dir, unit_name, "resources", hash)
}

/// Path where a fingerprint is stored for a given unit.
pub fn path(fp_dir: &Path, unit_name: &str) -> PathBuf {
    fp_dir.join(format!("{unit_name}.txt"))
}

/// Load a previously stored fingerprint, if it exists.
pub fn load(fp_dir: &Path, unit_name: &str) -> Option<Fingerprint> {
    let file = path(fp_dir, unit_name);
    std::fs::read_to_string(file).ok().map(|hash| Fingerprint {
        hash: hash.trim().to_string(),
    })
}

/// Save a fingerprint to disk.
pub fn save(fp_dir: &Path, unit_name: &str, fp: &Fingerprint) -> miette::Result<()> {
    let file = path(fp_dir, unit_name);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(kargo_util::errors::KargoError::Io)?;
    }
    std::fs::write(&file, &fp.hash).map_err(|e| {
        kargo_util::errors::KargoError::Fs {
            message: format!("Failed to write fingerprint: {e}"),
        }
        .into()
    })
}
