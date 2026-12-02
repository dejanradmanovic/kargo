//! `kargo clean` against a populated build directory, whole and per variant.

use std::path::Path;

use kargo_ops::ops_clean::{clean, CleanResult};

/// Create `path` and a file inside it, so the directory is non-empty.
fn populate(path: &Path) {
    std::fs::create_dir_all(path).expect("the temp dir is writable");
    std::fs::write(path.join("marker"), "x").expect("the temp file is writable");
}

#[test]
fn clean_removes_the_whole_build_directory_and_the_metadata_describing_it() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    populate(&project.join("build").join("jvm").join("dev"));
    populate(&project.join(".kargo").join("fingerprints"));
    populate(&project.join(".kargo").join("incremental").join("jvm").join("dev"));
    populate(&project.join(".kargo").join("dependencies"));

    let result = clean(project, None).expect("cleaning a temp project succeeds");

    assert!(
        matches!(result, CleanResult::AllCleaned),
        "a clean with no variant removes everything"
    );
    assert!(!project.join("build").exists(), "build/ was not removed");
    assert!(
        !project.join(".kargo").join("fingerprints").exists(),
        "stale fingerprints would let the next build skip compilation"
    );
    assert!(
        !project.join(".kargo").join("incremental").exists(),
        "no other command reclaims the incremental state, so a clean that leaves it leaves it for good"
    );
    assert!(
        project.join(".kargo").join("dependencies").exists(),
        "`clean` must not discard downloaded dependencies — that is `cache clean`"
    );
}

#[test]
fn clean_reclaims_metadata_left_behind_by_a_hand_deleted_build_directory() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    populate(&project.join(".kargo").join("incremental").join("jvm").join("dev"));

    let result = clean(project, None).expect("cleaning a temp project succeeds");

    assert!(
        matches!(result, CleanResult::AllCleaned),
        "`nothing to clean` has to mean nothing is left, not just that build/ had gone"
    );
    assert!(!project.join(".kargo").join("incremental").exists());
}

#[test]
fn clean_on_a_project_that_was_never_built_reports_nothing_to_clean() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let result = clean(tmp.path(), None).expect("there is nothing to fail on");

    assert!(
        matches!(result, CleanResult::NothingToClean),
        "no build directory is a distinct outcome from having cleaned one"
    );
}

#[test]
fn clean_with_a_variant_removes_only_that_variant() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let build = project.join("build");
    populate(&build.join("jvm").join("dev"));
    populate(&build.join("jvm").join("release"));

    let result = clean(project, Some("jvm/dev")).expect("cleaning one variant succeeds");

    match result {
        CleanResult::VariantCleaned(name) => assert_eq!(name, "jvm/dev"),
        _ => panic!("cleaning an existing variant reports which one it was"),
    }
    assert!(
        !build.join("jvm").join("dev").exists(),
        "the named variant was not removed"
    );
    assert!(
        build.join("jvm").join("release").exists(),
        "a sibling variant has to survive, or `--release` output is lost on every dev clean"
    );
}

#[test]
fn clean_with_an_unbuilt_variant_reports_it_as_not_found() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    populate(&project.join("build").join("jvm").join("dev"));

    let result = clean(project, Some("jvm/release")).expect("a missing variant is not an error");

    match result {
        CleanResult::VariantNotFound(name) => assert_eq!(name, "jvm/release"),
        _ => panic!("a variant that was never built is reported, not silently cleaned"),
    }
    assert!(
        project.join("build").join("jvm").join("dev").exists(),
        "nothing else may be touched when the named variant is absent"
    );
}

#[test]
fn clean_with_a_variant_removes_that_variants_incremental_state() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let state = project.join(".kargo").join("incremental").join("jvm");
    populate(&project.join("build").join("jvm").join("dev"));
    populate(&state.join("dev").join("main"));
    populate(&state.join("release").join("main"));

    clean(project, Some("jvm/dev")).expect("cleaning one variant succeeds");

    assert!(
        !state.join("dev").exists(),
        "the state describes output that has just gone, so the next build discards it unread"
    );
    assert!(
        state.join("release").exists(),
        "a sibling variant's state has to survive, or a dev clean costs the release build its incremental compilation"
    );
}

#[test]
fn clean_keeps_the_fingerprints_when_only_a_variant_is_cleaned() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    populate(&project.join("build").join("jvm").join("dev"));
    populate(&project.join(".kargo").join("fingerprints"));

    clean(project, Some("jvm/dev")).expect("cleaning one variant succeeds");

    assert!(
        project.join(".kargo").join("fingerprints").exists(),
        "the fingerprint store is shared across variants, so a variant clean leaves it"
    );
}
