mod support;

use std::path::Path;

use kargo_compiler::plugins::kapt::{kapt_processor_label, walkdir_has_java, KaptPaths};
use kargo_compiler::plugins::{ProcessorInfo, ProcessorKind};
use support::write;

fn processor(kind: ProcessorKind, name: &str) -> ProcessorInfo {
    ProcessorInfo {
        name: name.to_string(),
        group: "com.google.dagger".to_string(),
        artifact: name.to_string(),
        version: "2.51".to_string(),
        kind,
    }
}

// -- KaptPaths -------------------------------------------------------------

#[test]
fn kapt_paths_sit_under_the_targets_generated_kapt_directory() {
    let generated = Path::new("/build/jvm/dev/generated");

    let paths = KaptPaths::new(generated);

    let root = generated.join("kapt");
    assert_eq!(paths.sources, root.join("sources"));
    assert_eq!(paths.classes, root.join("classes"));
    assert_eq!(paths.stubs, root.join("stubs"));
}

#[test]
fn kapt_paths_keep_generated_sources_apart_from_javacs_classes() {
    // Only `sources` joins the main compilation; mixing the two would feed
    // javac's own output back into kotlinc.
    let paths = KaptPaths::new(Path::new("/generated"));

    assert_ne!(paths.sources, paths.classes);
    assert_ne!(paths.sources, paths.stubs);
    assert_ne!(paths.classes, paths.stubs);
}

#[test]
fn kapt_paths_are_per_target() {
    let jvm = KaptPaths::new(Path::new("/build/jvm/dev/generated"));
    let android = KaptPaths::new(Path::new("/build/android/dev/generated"));

    assert_ne!(
        jvm.sources, android.sources,
        "two targets process separately, so their output cannot collide"
    );
}

// -- walkdir_has_java ------------------------------------------------------

#[test]
fn a_directory_with_a_generated_java_file_has_java() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    write(&tmp.path().join("Gen.java"), "class Gen {}");

    assert!(
        walkdir_has_java(tmp.path()),
        "generated Java has to be compiled by javac after the KAPT pass"
    );
}

#[test]
fn a_nested_generated_java_file_is_found() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    write(
        &tmp.path()
            .join("com")
            .join("example")
            .join("DaggerApp.java"),
        "class DaggerApp {}",
    );

    assert!(
        walkdir_has_java(tmp.path()),
        "processors write into package directories, so the search has to recurse"
    );
}

#[test]
fn a_directory_of_kotlin_only_has_no_java() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    write(&tmp.path().join("Gen.kt"), "class Gen");
    write(&tmp.path().join("notes.txt"), "x");

    assert!(
        !walkdir_has_java(tmp.path()),
        "a KSP-only project generates no Java, so javac must not be invoked"
    );
}

#[test]
fn an_empty_directory_has_no_java() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(!walkdir_has_java(tmp.path()));
}

#[test]
fn a_missing_directory_has_no_java() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        !walkdir_has_java(&tmp.path().join("never-created")),
        "a processor that generated nothing leaves no directory, which is not an error"
    );
}

// -- kapt_processor_label --------------------------------------------------

#[test]
fn the_label_names_only_the_kapt_processors() {
    let processors = vec![
        processor(ProcessorKind::Kapt, "dagger-compiler"),
        processor(ProcessorKind::Ksp, "koin-ksp-compiler"),
    ];

    let label = kapt_processor_label(&processors);

    assert!(label.contains("dagger-compiler"), "got: {label}");
    assert!(
        !label.contains("koin-ksp-compiler"),
        "a KSP processor cannot be blamed for a KAPT failure: {label}"
    );
}

#[test]
fn the_label_joins_several_kapt_processors() {
    let processors = vec![
        processor(ProcessorKind::Kapt, "dagger-compiler"),
        processor(ProcessorKind::Kapt, "auto-value"),
    ];

    let label = kapt_processor_label(&processors);

    assert!(
        label.contains("dagger-compiler") && label.contains("auto-value"),
        "with no way to tell which failed, both are named: {label}"
    );
    assert!(label.contains(", "), "got: {label}");
}

#[test]
fn the_label_falls_back_when_only_ksp_processors_are_declared() {
    let processors = vec![processor(ProcessorKind::Ksp, "koin-ksp-compiler")];

    assert_eq!(
        kapt_processor_label(&processors),
        "the KAPT processors",
        "a generic name beats naming the wrong processor"
    );
}
