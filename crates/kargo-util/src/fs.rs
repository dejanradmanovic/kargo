//! Filesystem helpers: ancestor search and directory creation.

use std::path::{Path, PathBuf};

/// Walk up from `start` looking for a file named `filename`.
/// Returns the path to the directory containing the file, or `None`.
pub fn find_ancestor_with(start: &Path, filename: &str) -> Option<PathBuf> {
    let mut current = start;
    loop {
        let candidate = current.join(filename);
        if candidate.is_file() {
            return Some(current.to_path_buf());
        }
        current = current.parent()?;
    }
}

/// Ensure a directory exists, creating it and any parents if needed.
///
/// # Errors
///
/// Whatever `std::fs::create_dir_all` returns: the path exists as something
/// other than a directory, or a component cannot be created.
pub fn ensure_dir(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        std::fs::create_dir_all(path)?;
    }
    Ok(())
}

/// Visit every file under `dir`, recursively, in whatever order the
/// filesystem lists entries.
///
/// The visitor is handed the [`DirEntry`](std::fs::DirEntry) rather than a
/// path, so a caller that only needs the name or the length does not pay for
/// a `PathBuf` it discards. Descent is decided from `entry.file_type()`, which
/// `read_dir` already returned, rather than from a fresh `stat` per entry:
/// these walks run on every build, and on Windows that stat dominates them.
///
/// An unreadable directory contributes nothing instead of failing. Every
/// caller is summarising a tree, and one that cannot be read in full is
/// answered by the build that follows rather than by this.
pub fn walk_files(dir: &Path, visit: &mut impl FnMut(&std::fs::DirEntry)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if is_dir(&entry) {
            walk_files(&entry.path(), visit);
        } else {
            visit(&entry);
        }
    }
}

fn is_dir(entry: &std::fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(kind) if !kind.is_symlink() => kind.is_dir(),
        // A symlink's own type says nothing about what it points at, and these
        // walks have always followed one.
        _ => entry.path().is_dir(),
    }
}

/// Recursively compute total size of a directory in bytes.
pub fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    walk_files(path, &mut |entry| {
        total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
    });
    total
}
