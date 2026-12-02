//! Deleting from a cache what a resolution no longer needs.
//!
//! The layout is the whole of the algorithm: `<root>/<group-path>/<artifact>/
//! <version>/`, so a directory holding files is a version directory and the
//! coordinate is read back from its depth below the root. Nothing here reads a
//! lockfile or a manifest -- what to keep arrives as a set, decided by the
//! caller that resolved it.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use super::Coordinate;

/// Remove every version directory under `root` whose coordinate is not in
/// `keep`, and report how many went.
pub(super) fn to_keep_set(root: &Path, keep: &HashSet<Coordinate>) -> u32 {
    let mut removed = 0;
    descend(root, root, keep, &mut removed);
    removed
}

fn descend(root: &Path, current: &Path, keep: &HashSet<Coordinate>, removed: &mut u32) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        if holds_a_file(&path) {
            if version_dir(root, &path, keep) {
                *removed += 1;
            }
        } else {
            descend(root, &path, keep, removed);
            remove_if_empty(&path);
        }
    }
}

// A directory holding only a POM is left alone: the resolver caches POMs for
// versions that lose "nearest wins", and those are harmless.
fn version_dir(root: &Path, path: &Path, keep: &HashSet<Coordinate>) -> bool {
    let Some(coordinate) = reconstruct_coordinate(root, path) else {
        return false;
    };
    if keep.contains(&coordinate) || !holds_an_artifact(path) {
        return false;
    }

    if let Err(e) = fs::remove_dir_all(path) {
        tracing::warn!("Failed to remove pruned cache artifact {}: {e}", path.display());
    }
    true
}

// Holding a file is what marks a directory as a version directory rather than a
// group or artifact level above one.
fn holds_a_file(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().any(|e| e.path().is_file()))
        .unwrap_or(false)
}

// Both packagings a build compiles against. An Android library publishes an
// `.aar` and no jar, so a check for jars alone would read its version
// directory as POM-only and keep it forever.
fn holds_an_artifact(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| {
            entries.flatten().any(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext == crate::repository::JAR_PACKAGING || ext == crate::aar::PACKAGING)
            })
        })
        .unwrap_or(false)
}

// A directory that cannot be read is treated as empty, which is what the
// removal attempt then reports.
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

// `<root>/org/jetbrains/kotlin/kotlin-stdlib/2.3.0` reads back as
// `("org.jetbrains.kotlin", "kotlin-stdlib", "2.3.0")`.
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

// `reconstruct_coordinate` is the one piece with a wrong answer available to
// it -- a path too shallow to be a version directory -- and it is private.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_version_directory_reads_back_as_its_coordinate() {
        let root = PathBuf::from("/cache");
        let dir = root.join("org/jetbrains/kotlin/kotlin-stdlib/2.3.0");

        assert_eq!(
            reconstruct_coordinate(&root, &dir),
            Some((
                "org.jetbrains.kotlin".to_string(),
                "kotlin-stdlib".to_string(),
                "2.3.0".to_string()
            )),
            "the group is every component above the artifact, rejoined with dots"
        );
    }

    #[test]
    fn a_path_too_shallow_to_be_a_version_directory_is_not_one() {
        let root = PathBuf::from("/cache");

        assert!(
            reconstruct_coordinate(&root, &root.join("com/example")).is_none(),
            "two components cannot carry a group, an artifact and a version, and guessing \
             one would delete the wrong directory"
        );
    }

    #[test]
    fn a_directory_outside_the_root_has_no_coordinate() {
        assert!(
            reconstruct_coordinate(Path::new("/cache"), Path::new("/elsewhere/com/example/lib/1.0")).is_none(),
            "the coordinate is read from the depth below the root, so there has to be one"
        );
    }
}
