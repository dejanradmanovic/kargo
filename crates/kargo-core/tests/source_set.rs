//! `SourceSet` construction, its directories and its `depends_on` chain.

use kargo_core::source_set::{Override, SourceSet};
use std::path::{Path, PathBuf};

#[test]
fn new_sets_correct_kotlin_and_resource_dirs() {
    let base = PathBuf::from("/project/src");
    let set = SourceSet::new("commonMain", base.clone());

    assert_eq!(set.kotlin_dirs, vec![PathBuf::from("/project/src/commonMain/kotlin")]);
    assert_eq!(
        set.resource_dirs,
        vec![PathBuf::from("/project/src/commonMain/resources")]
    );
}

#[test]
fn new_name_stored_correctly() {
    let base = PathBuf::from("/base");
    let set = SourceSet::new("jvmMain", base);
    assert_eq!(set.name, "jvmMain");
}

#[test]
fn with_depends_on_adds_parent() {
    let base = PathBuf::from("/base");
    let set = SourceSet::new("freeMain", base).with_depends_on("commonMain");
    assert!(set.depends_on.contains("commonMain"));
}

#[test]
fn with_depends_on_chained() {
    let base = PathBuf::from("/base");
    let set = SourceSet::new("freeRelease", base)
        .with_depends_on("commonMain")
        .with_depends_on("freeMain");
    assert!(set.depends_on.contains("commonMain"));
    assert!(set.depends_on.contains("freeMain"));
    assert_eq!(set.depends_on.len(), 2);
}

#[test]
fn exists_returns_false_for_nonexistent_dirs() {
    let base = PathBuf::from("/nonexistent/nowhere");
    let set = SourceSet::new("main", base);
    assert!(!set.exists());
}

#[test]
fn apply_resolves_declared_dirs_against_the_project_root() {
    let mut set = SourceSet::new("jvmMain", PathBuf::from("/project/src"));
    let declared = Override {
        kotlin: vec![PathBuf::from("legacy/src/java")],
        resources: vec![PathBuf::from("legacy/src/resources")],
        ..Override::default()
    };

    set.apply(&declared, Path::new("/project"));

    assert_eq!(set.kotlin_dirs, vec![PathBuf::from("/project/legacy/src/java")]);
    assert_eq!(set.resource_dirs, vec![PathBuf::from("/project/legacy/src/resources")]);
}

#[test]
fn apply_keeps_the_conventional_dirs_a_declaration_omits() {
    let mut set = SourceSet::new("jvmMain", PathBuf::from("/project/src"));
    let declared = Override {
        depends_on: vec!["commonMain".to_string()],
        ..Override::default()
    };

    set.apply(&declared, Path::new("/project"));

    assert_eq!(set.kotlin_dirs, vec![PathBuf::from("/project/src/jvmMain/kotlin")]);
    assert_eq!(set.depends_on.iter().cloned().collect::<Vec<_>>(), vec!["commonMain"]);
}

#[test]
fn apply_replaces_the_parents_rather_than_adding_to_them() {
    let mut set = SourceSet::new("iosArm64Main", PathBuf::from("/project/src")).with_depends_on("iosMain");
    let declared = Override {
        depends_on: vec!["appleMain".to_string()],
        ..Override::default()
    };

    set.apply(&declared, Path::new("/project"));

    assert_eq!(set.depends_on.iter().cloned().collect::<Vec<_>>(), vec!["appleMain"]);
}
