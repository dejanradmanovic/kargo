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

#[test]
fn ancestors_of_a_js_target() {
    let h = SourceSetHierarchy::standard();
    let ancestors = h.ancestors_of("wasmJs");
    assert_eq!(ancestors, vec!["jsAndWasm", "common"]);
}

#[test]
fn chain_of_runs_from_common_down_to_the_leaf() {
    let h = SourceSetHierarchy::standard();
    let chain = h.chain_of("iosArm64");
    assert_eq!(chain, vec!["common", "native", "apple", "ios", "iosArm64"]);
}

#[test]
fn chain_of_an_unknown_name_is_just_itself() {
    let h = SourceSetHierarchy::standard();
    let chain = h.chain_of("doesNotExist");
    assert_eq!(chain, vec!["doesNotExist"]);
}

#[test]
fn intermediates_come_parent_before_child() {
    let h = SourceSetHierarchy::standard();
    let intermediates = h.intermediates_for(&["iosArm64"]);
    assert_eq!(
        intermediates,
        vec!["common", "native", "apple", "ios"],
        "a set declares a dependency on the one above it, so the one above it comes first"
    );
}
