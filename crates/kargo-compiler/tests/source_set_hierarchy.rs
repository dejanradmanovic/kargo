//! The source-set hierarchy: a target's ancestors, and the intermediate sets a mix of targets
//! implies.

use kargo_compiler::source_set_hierarchy::SourceSetHierarchy;

#[test]
fn ancestors_of_leaf_target() {
    let h = SourceSetHierarchy::standard();
    let ancestors = h.ancestors_of("iosArm64");
    assert_eq!(ancestors, vec!["ios", "apple", "native", "common"]);
}

#[test]
fn ancestors_of_jvm() {
    let h = SourceSetHierarchy::standard();
    let ancestors = h.ancestors_of("jvm");
    assert_eq!(ancestors, vec!["common"]);
}

#[test]
fn ancestors_of_intermediate() {
    let h = SourceSetHierarchy::standard();
    let ancestors = h.ancestors_of("apple");
    assert_eq!(ancestors, vec!["native", "common"]);
}

#[test]
fn ancestors_of_unknown() {
    let h = SourceSetHierarchy::standard();
    let ancestors = h.ancestors_of("doesNotExist");
    assert!(ancestors.is_empty());
}

#[test]
fn intermediates_for_mixed_targets() {
    let h = SourceSetHierarchy::standard();
    let intermediates = h.intermediates_for(&["iosArm64", "jvm"]);
    assert!(intermediates.contains(&"common"));
    assert!(intermediates.contains(&"native"));
    assert!(intermediates.contains(&"apple"));
    assert!(intermediates.contains(&"ios"));
}

#[test]
fn intermediates_deduplicates() {
    let h = SourceSetHierarchy::standard();
    let intermediates = h.intermediates_for(&["iosArm64", "iosX64"]);
    let ios_count = intermediates.iter().filter(|&&s| s == "ios").count();
    assert_eq!(ios_count, 1);
}
