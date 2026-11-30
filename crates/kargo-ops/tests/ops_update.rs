//! `kargo update`: which dependencies `--dep` selects, what the report says,
//! and how the new versions are written back into `Kargo.toml`.
//!
//! Discovering the latest version needs a repository; deciding and applying
//! does not. The manifest edit is the dangerous half — a wrong key corrupts a
//! file the user wrote by hand — so it is tested against real TOML.

use kargo_ops::ops_update::{apply_updates, dep_filter_matches, render_updates, update, UpdateEntry, UpdateOptions};
use toml_edit::DocumentMut;

fn entry(key: &str, group: &str, artifact: &str, old: &str, new: &str, section: &str) -> UpdateEntry {
    UpdateEntry {
        key: key.into(),
        group: group.into(),
        artifact: artifact.into(),
        old_version: old.into(),
        new_version: new.into(),
        section: section.into(),
    }
}

// -- --dep filtering -------------------------------------------------------

#[test]
fn dep_filter_accepts_the_manifest_key() {
    assert!(dep_filter_matches(
        "coroutines",
        "coroutines",
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core"
    ));
}

#[test]
fn dep_filter_accepts_the_bare_artifact_name() {
    assert!(dep_filter_matches(
        "kotlinx-coroutines-core",
        "coroutines",
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core"
    ));
}

#[test]
fn dep_filter_accepts_a_full_coordinate() {
    assert!(dep_filter_matches(
        "org.jetbrains.kotlinx:kotlinx-coroutines-core",
        "coroutines",
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core"
    ));
}

#[test]
fn dep_filter_rejects_an_unrelated_dependency() {
    assert!(
        !dep_filter_matches(
            "junit",
            "coroutines",
            "org.jetbrains.kotlinx",
            "kotlinx-coroutines-core"
        ),
        "--dep names one dependency, so everything else has to be skipped"
    );
}

#[test]
fn dep_kotlin_selects_only_the_kotlin_entry() {
    // The compiler version is pushed onto the candidate list under the key
    // `kotlin`, so that is what `--dep kotlin` matches.
    assert!(dep_filter_matches(
        "kotlin",
        "kotlin",
        "org.jetbrains.kotlin",
        "kotlin-stdlib"
    ));
    assert!(
        !dep_filter_matches("kotlin", "junit", "junit", "junit"),
        "`--dep kotlin` must not sweep in every other dependency"
    );
}

#[test]
fn dep_filter_does_not_match_a_group_on_its_own() {
    assert!(
        !dep_filter_matches(
            "org.jetbrains.kotlinx",
            "coroutines",
            "org.jetbrains.kotlinx",
            "kotlinx-coroutines-core"
        ),
        "a group alone is ambiguous between its artifacts"
    );
}

#[test]
fn the_report_names_the_coordinate_the_versions_and_the_section() {
    let lines = render_updates(
        &[entry(
            "coroutines",
            "org.jetbrains.kotlinx",
            "kotlinx-coroutines-core",
            "1.8.0",
            "1.9.0",
            "dependencies",
        )],
        false,
    );

    assert_eq!(
        lines,
        ["updated org.jetbrains.kotlinx:kotlinx-coroutines-core 1.8.0 -> 1.9.0 [dependencies]".to_string()]
    );
}

#[test]
fn a_dry_run_says_would_update_instead() {
    let lines = render_updates(
        &[entry("junit", "junit", "junit", "4.13.1", "4.13.2", "dev-dependencies")],
        true,
    );

    assert!(
        lines[0].starts_with("would update "),
        "a dry run must not claim it changed anything, got: {}",
        lines[0]
    );
}

#[test]
fn the_kotlin_entry_is_labelled_kotlin_rather_than_by_coordinate() {
    let lines = render_updates(
        &[entry(
            "kotlin",
            "org.jetbrains.kotlin",
            "kotlin-stdlib",
            "2.2.0",
            "2.3.0",
            "package.kotlin",
        )],
        false,
    );

    assert_eq!(
        lines,
        ["updated kotlin 2.2.0 -> 2.3.0 [package.kotlin]".to_string()],
        "the compiler version is not a dependency coordinate to the user"
    );
}

#[test]
fn an_empty_update_list_renders_no_lines() {
    assert!(render_updates(&[], false).is_empty());
}

const MANIFEST: &str = r#"[package]
name = "demo"
version = "0.1.0"
# the compiler version, kept in step with the stdlib
kotlin = "2.2.0"

[dependencies]
coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"

[dev-dependencies]
junit = "junit:junit:4.13.1"

[target.jvm.dependencies]
jvm-only = "com.example:jvm-lib:1.0.0"
"#;

/// `UpdateOptions` carrying just a `--dep` filter; every other field default.
fn options(dep: Option<&str>) -> UpdateOptions {
    UpdateOptions {
        dep: dep.map(Into::into),
        ..UpdateOptions::default()
    }
}

fn apply(updates: &[UpdateEntry]) -> String {
    let mut doc: DocumentMut = MANIFEST.parse().expect("the fixture manifest is valid TOML");
    apply_updates(&mut doc, updates);
    doc.to_string()
}

#[test]
fn a_dependency_is_rewritten_as_a_full_coordinate() {
    let out = apply(&[entry(
        "coroutines",
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core",
        "1.8.0",
        "1.9.0",
        "dependencies",
    )]);

    assert!(
        out.contains(r#"coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.9.0""#),
        "the whole coordinate is rewritten, not just the version: {out}"
    );
    assert!(!out.contains("1.8.0"), "the old version should be gone: {out}");
}

#[test]
fn a_dev_dependency_is_rewritten_in_its_own_section() {
    let out = apply(&[entry("junit", "junit", "junit", "4.13.1", "4.13.2", "dev-dependencies")]);

    assert!(out.contains(r#"junit = "junit:junit:4.13.2""#), "{out}");
    assert!(
        out.contains(r#"coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0""#),
        "the other sections are untouched: {out}"
    );
}

#[test]
fn the_kotlin_version_is_written_as_a_bare_version() {
    let out = apply(&[entry(
        "kotlin",
        "org.jetbrains.kotlin",
        "kotlin-stdlib",
        "2.2.0",
        "2.3.0",
        "package.kotlin",
    )]);

    assert!(
        out.contains(r#"kotlin = "2.3.0""#),
        "package.kotlin holds a version, not a coordinate: {out}"
    );
    assert!(
        !out.contains("kotlin-stdlib"),
        "the stdlib coordinate is an implementation detail of the lookup: {out}"
    );
}

#[test]
fn a_target_dependency_is_written_under_its_target() {
    let out = apply(&[entry(
        "jvm-only",
        "com.example",
        "jvm-lib",
        "1.0.0",
        "1.1.0",
        "target.jvm",
    )]);

    assert!(out.contains(r#"jvm-only = "com.example:jvm-lib:1.1.0""#), "{out}");
    assert!(
        out.contains("[target.jvm.dependencies]"),
        "the existing table should be reused rather than a new one appended: {out}"
    );
}

#[test]
fn comments_and_layout_survive_the_edit() {
    let out = apply(&[entry(
        "coroutines",
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core",
        "1.8.0",
        "1.9.0",
        "dependencies",
    )]);

    assert!(
        out.contains("# the compiler version, kept in step with the stdlib"),
        "toml_edit is used precisely so a hand-written manifest keeps its comments: {out}"
    );
    assert!(out.starts_with("[package]"), "section order should be preserved: {out}");
}

#[test]
fn an_unknown_section_is_left_alone() {
    let out = apply(&[entry(
        "mystery",
        "com.example",
        "mystery",
        "1.0.0",
        "2.0.0",
        "flavors.demo.dependencies",
    )]);

    assert_eq!(
        out, MANIFEST,
        "a section this does not understand must be skipped, not written to a guessed key"
    );
}

#[test]
fn several_updates_apply_together() {
    let out = apply(&[
        entry(
            "coroutines",
            "org.jetbrains.kotlinx",
            "kotlinx-coroutines-core",
            "1.8.0",
            "1.9.0",
            "dependencies",
        ),
        entry("junit", "junit", "junit", "4.13.1", "4.13.2", "dev-dependencies"),
        entry(
            "kotlin",
            "org.jetbrains.kotlin",
            "kotlin-stdlib",
            "2.2.0",
            "2.3.0",
            "package.kotlin",
        ),
    ]);

    assert!(out.contains("kotlinx-coroutines-core:1.9.0"), "{out}");
    assert!(out.contains("junit:junit:4.13.2"), "{out}");
    assert!(out.contains(r#"kotlin = "2.3.0""#), "{out}");
}

#[test]
fn applying_no_updates_leaves_the_manifest_byte_identical() {
    assert_eq!(apply(&[]), MANIFEST);
}

#[tokio::test]
async fn an_update_whose_filter_matches_nothing_reports_up_to_date() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    std::fs::write(tmp.path().join("Kargo.toml"), MANIFEST).expect("the temp dir is writable");

    // No candidate survives the filter, so nothing is requested and the
    // manifest is never rewritten — the whole command runs offline.
    update(tmp.path(), &options(Some("nonexistent")))
        .await
        .expect("finding nothing to update is a success");

    let after = std::fs::read_to_string(tmp.path().join("Kargo.toml")).expect("the manifest is readable");
    assert_eq!(
        after, MANIFEST,
        "a run that found no updates must leave the manifest byte-identical"
    );
}

#[tokio::test]
async fn an_update_without_a_manifest_names_the_file() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let err = update(tmp.path(), &options(None))
        .await
        .expect_err("there is no project to update");

    assert!(
        format!("{err:?}").contains("Kargo.toml"),
        "the error has to name what is missing, got: {err:?}"
    );
}
