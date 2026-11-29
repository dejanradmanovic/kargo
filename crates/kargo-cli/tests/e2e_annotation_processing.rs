//! End-to-end annotation processing against the sample projects in
//! `tests/projects/`.
//!
//! These compile real Kotlin with real processors — Dagger through KAPT, Koin
//! through KSP — so they need a network, a Kotlin toolchain, and a JDK, and
//! the first run spends minutes downloading all three. That makes them
//! opt-in: set `KARGO_E2E=1` to run them, and `cargo test` otherwise skips
//! them with a note.
//!
//! The plain build path — artifacts, the build cache, lockfile stability — is
//! covered by `e2e_sample_projects`, which shares the harness in `support`.

use std::path::PathBuf;

#[macro_use]
mod support;

use support::{copy_sample, generated, kargo_err, kargo_ok, read, walk, write};

#[test]
fn kapt_runs_dagger_and_the_program_uses_what_it_generated() {
    require_e2e!("kapt_runs_dagger_and_the_program_uses_what_it_generated");
    let project = copy_sample("kapt-sample");
    let dir = project.path();

    let stdout = kargo_ok(dir, &["run"]).stdout;
    assert!(
        stdout.contains("powered by Dagger 2 + KAPT"),
        "the program did not run against the generated Dagger component:\n{stdout}"
    );

    let kapt = generated(dir).join("kapt");
    assert!(
        kapt.join("sources")
            .join("com")
            .join("example")
            .join("di")
            .join("DaggerAppComponent.java")
            .is_file(),
        "Dagger did not generate a component into kapt/sources"
    );

    // Stub generation covers every Kotlin source, not just the annotated ones:
    // a processor that cannot see a declaration cannot resolve references to it.
    let stubs = kapt.join("stubs").join("com").join("example");
    for stub in [
        stubs.join("MainKt.java"),
        stubs.join("di").join("AppComponent.java"),
        stubs.join("di").join("AppModule.java"),
        stubs.join("service").join("GreetingService.java"),
    ] {
        assert!(stub.is_file(), "missing Java stub {}", stub.display());
    }
    let component_stub = read(&stubs.join("di").join("AppComponent.java"));
    assert!(
        component_stub.contains("@dagger.Component"),
        "the stub dropped the annotation the processor keys on:\n{component_stub}"
    );
}

#[test]
fn kapt_options_reach_the_processor() {
    require_e2e!("kapt_options_reach_the_processor");
    let project = copy_sample("kapt-sample");
    let dir = project.path();

    // Dagger validates the values of its own options, so a value it rejects is
    // proof the option arrived — nothing else can produce this diagnostic.
    let manifest = dir.join("Kargo.toml");
    let contents = read(&manifest).replace(
        r#""dagger.fastInit" = "enabled""#,
        r#""dagger.fastInit" = "nonsense""#,
    );
    assert!(
        contents.contains("nonsense"),
        "the sample no longer declares dagger.fastInit under [kapt-options]"
    );
    write(&manifest, &contents);

    let combined = kargo_err(dir, &["build"]).combined();
    assert!(
        combined.contains("dagger.fastInit"),
        "the processor never saw the option:\n{combined}"
    );
}

#[test]
fn a_processor_error_names_the_processor() {
    require_e2e!("a_processor_error_names_the_processor");
    let project = copy_sample("kapt-sample");
    let dir = project.path();

    // Drop the binding the component asks for: Dagger reports a missing
    // binding, which has to arrive as Dagger's error and not as a javac one.
    let module = dir
        .join("src")
        .join("main")
        .join("kotlin")
        .join("com")
        .join("example")
        .join("di")
        .join("AppModule.kt");
    write(
        &module,
        "package com.example.di\n\nimport dagger.Module\n\n@Module\nabstract class AppModule\n",
    );

    let combined = kargo_err(dir, &["build"]).combined();
    assert!(
        combined.contains("kargo::annotation_processing"),
        "a processor failure was not reported as one:\n{combined}"
    );
    assert!(
        combined.contains("dagger-compiler"),
        "the failure did not name the processor:\n{combined}"
    );
    assert!(
        combined.contains("[Dagger/MissingBinding]"),
        "the processor's own diagnostic was not relayed:\n{combined}"
    );
}

#[test]
fn a_deleted_declaration_drops_the_source_generated_for_it() {
    require_e2e!("a_deleted_declaration_drops_the_source_generated_for_it");
    let project = copy_sample("kapt-sample");
    let dir = project.path();
    let service = dir
        .join("src")
        .join("main")
        .join("kotlin")
        .join("com")
        .join("example")
        .join("service")
        .join("GreetingService.kt");
    let original = read(&service);

    write(
        &service,
        &format!("{original}\nclass Farewell @javax.inject.Inject constructor()\n"),
    );
    kargo_ok(dir, &["build"]);

    let factory = generated(dir)
        .join("kapt")
        .join("sources")
        .join("com")
        .join("example")
        .join("service")
        .join("Farewell_Factory.java");
    assert!(
        factory.is_file(),
        "Dagger did not generate a factory for the added class"
    );

    write(&service, &original);
    kargo_ok(dir, &["build"]);
    assert!(
        !factory.exists(),
        "a stale generated source outlived the declaration it came from"
    );
}

#[test]
fn kapt_and_ksp_run_in_the_same_build() {
    require_e2e!("kapt_and_ksp_run_in_the_same_build");
    let project = copy_sample("mixed-ap-sample");
    let dir = project.path();

    let stdout = kargo_ok(dir, &["run"]).stdout;
    assert!(
        stdout.contains("Dagger 2 via KAPT"),
        "the KAPT half did not run:\n{stdout}"
    );
    assert!(
        stdout.contains("Koin via KSP"),
        "the KSP half did not run:\n{stdout}"
    );

    assert!(
        generated(dir)
            .join("kapt")
            .join("sources")
            .join("com")
            .join("example")
            .join("dagger")
            .join("DaggerGreetingComponent.java")
            .is_file(),
        "KAPT generated nothing"
    );

    let ksp_kotlin = generated(dir).join("ksp").join("kotlin");
    let koin_generated: Vec<PathBuf> = walk(&ksp_kotlin)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|ext| ext == "kt"))
        .collect();
    assert!(
        !koin_generated.is_empty(),
        "KSP generated nothing into {}",
        ksp_kotlin.display()
    );

    // Dagger ships a KSP processor as well as a KAPT one. Only the KAPT one is
    // declared, so the KSP pass must not have run it too.
    let kapt_sources = generated(dir).join("kapt").join("sources");
    let dagger_from_ksp: Vec<PathBuf> = walk(&ksp_kotlin)
        .into_iter()
        .chain(walk(&generated(dir).join("ksp").join("java")))
        .filter(|p| {
            p.file_name()
                .is_some_and(|f| f.to_string_lossy().starts_with("DaggerGreetingComponent"))
        })
        .collect();
    assert!(
        dagger_from_ksp.is_empty(),
        "the KSP pass ran Dagger as well, which duplicates {}: {dagger_from_ksp:?}",
        kapt_sources.display()
    );
}
