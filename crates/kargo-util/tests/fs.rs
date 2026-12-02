//! Filesystem helpers: ancestor search and idempotent directory creation.

use kargo_util::fs::{ensure_dir, find_ancestor_with};
use tempfile::TempDir;

#[test]
fn find_ancestor_with_direct() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Kargo.toml"), "").unwrap();
    let result = find_ancestor_with(tmp.path(), "Kargo.toml");
    assert_eq!(result, Some(tmp.path().to_path_buf()));
}

#[test]
fn find_ancestor_with_nested() {
    let tmp = TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Kargo.toml"), "").unwrap();
    let nested = tmp.path().join("a").join("b").join("c");
    std::fs::create_dir_all(&nested).unwrap();
    let result = find_ancestor_with(&nested, "Kargo.toml");
    assert_eq!(result, Some(tmp.path().to_path_buf()));
}

#[test]
fn find_ancestor_with_not_found() {
    let tmp = TempDir::new().unwrap();
    let result = find_ancestor_with(tmp.path(), "NonExistent.file");
    assert_eq!(result, None);
}

#[test]
fn ensure_dir_creates_nested() {
    let tmp = TempDir::new().unwrap();
    let deep = tmp.path().join("x").join("y").join("z");
    assert!(!deep.exists());
    ensure_dir(&deep).unwrap();
    assert!(deep.is_dir());
}

#[test]
fn ensure_dir_idempotent() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("already");
    std::fs::create_dir(&dir).unwrap();
    ensure_dir(&dir).unwrap();
    assert!(dir.is_dir());
}

#[test]
fn walk_files_visits_every_file_at_every_depth() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("a").join("b")).unwrap();
    std::fs::write(tmp.path().join("top.txt"), b"1").unwrap();
    std::fs::write(tmp.path().join("a").join("mid.txt"), b"22").unwrap();
    std::fs::write(tmp.path().join("a").join("b").join("deep.txt"), b"333").unwrap();

    let mut names = Vec::new();
    kargo_util::fs::walk_files(tmp.path(), &mut |entry| {
        names.push(entry.file_name().to_string_lossy().to_string());
    });
    names.sort();

    assert_eq!(
        names,
        vec!["deep.txt", "mid.txt", "top.txt"],
        "a nested tree has to be visited whole, and directories are not visited as files"
    );
}

#[test]
fn walk_files_on_a_directory_that_does_not_exist_visits_nothing() {
    let tmp = TempDir::new().unwrap();
    let mut visited = 0;

    kargo_util::fs::walk_files(&tmp.path().join("absent"), &mut |_| visited += 1);

    assert_eq!(
        visited, 0,
        "every caller is summarising a tree, so one that cannot be read is empty rather \
         than an error"
    );
}

#[test]
fn dir_size_sums_every_file_at_every_depth() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("nested")).unwrap();
    std::fs::write(tmp.path().join("top.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(tmp.path().join("nested").join("deep.bin"), vec![0u8; 23]).unwrap();

    assert_eq!(
        kargo_util::fs::dir_size(tmp.path()),
        123,
        "the cache's eviction budget is this number, so a missed file is a cache that \
         grows past its limit"
    );
}

#[test]
fn dir_size_of_a_directory_that_does_not_exist_is_zero() {
    let tmp = TempDir::new().unwrap();

    assert_eq!(kargo_util::fs::dir_size(&tmp.path().join("absent")), 0);
}
