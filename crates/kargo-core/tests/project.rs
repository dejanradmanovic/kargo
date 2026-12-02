//! The project-local `.kargo/` layout every command reads from one place.

use std::path::Path;

use kargo_core::project::{self, Metadata};

#[test]
fn the_metadata_directory_sits_inside_the_project() {
    assert!(project::dir(Path::new("/p")).ends_with(".kargo"));
}

#[test]
fn every_kind_lives_in_its_own_subdirectory() {
    let names: Vec<&str> = Metadata::ALL.iter().map(|kind| kind.dir_name()).collect();

    assert_eq!(
        names,
        ["dependencies", "fingerprints", "incremental"],
        "the names are the on-disk layout, so renaming one orphans what is already there"
    );
}

#[test]
fn a_kinds_path_is_its_name_under_the_metadata_directory() {
    let path = Metadata::Incremental.path(Path::new("/p"));

    assert_eq!(
        path,
        project::dir(Path::new("/p")).join("incremental"),
        "the three commands acting on `.kargo/` derive their paths from this"
    );
}

#[test]
fn the_kinds_are_distinct() {
    let mut paths: Vec<_> = Metadata::ALL.iter().map(|kind| kind.path(Path::new("/p"))).collect();
    paths.sort();
    paths.dedup();

    assert_eq!(
        paths.len(),
        Metadata::ALL.len(),
        "two kinds sharing a directory would have each clean take the other with it"
    );
}
