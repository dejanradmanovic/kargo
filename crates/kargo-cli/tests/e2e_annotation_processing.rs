//! End-to-end annotation processing against the sample projects in
//! `tests/projects/`.
//!
//! These compile real Kotlin with real processors — Dagger through KAPT, Koin
//! through KSP — so they need a network, a Kotlin toolchain, and a JDK, and
//! the first run spends minutes downloading all three. That makes them
//! opt-in: set `KARGO_E2E=1` to run them, and `cargo test` otherwise skips
//! them with a note.
//!
//! Each test works on a copy of the sample, including its `.kargo/` dependency
//! cache if one is there, so a developer who has run the samples once does not
//! re-download anything and the sample itself is never modified.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

/// Whether the opt-in end-to-end tests should run.
fn enabled() -> bool {
    match std::env::var("KARGO_E2E") {
        Ok(value) => !value.is_empty() && value != "0",
        Err(_) => false,
    }
}

macro_rules! require_e2e {
    ($name:expr) => {
        if !enabled() {
            eprintln!("skipping {}: set KARGO_E2E=1 to run it", $name);
            return;
        }
    };
}

fn samples_dir() -> PathBuf {
    // crates/kargo-cli -> repository root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("projects")
}

/// Copy a sample project into a temporary directory, skipping build output.
fn copy_sample(name: &str) -> TempDir {
    let source = samples_dir().join(name);
    assert!(
        source.is_dir(),
        "sample project {name} is missing at {}",
        source.display()
    );

    let tmp = TempDir::new().expect("create temp dir");
    copy_tree(&source, tmp.path());
    tmp
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create destination directory");
    for entry in fs::read_dir(from).expect("read sample directory").flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == "build" {
            continue;
        }
        let target = to.join(&name);
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).expect("copy sample file");
        }
    }
}

#[allow(deprecated)]
fn kargo_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("kargo").expect("kargo binary");
    cmd.current_dir(dir);
    // Downloading a toolchain and a dozen processor JARs is slow, and a cold
    // cache on a slow link should not read as a failure.
    cmd.timeout(std::time::Duration::from_secs(900));
    cmd
}

fn generated(project: &Path) -> PathBuf {
    project
        .join("build")
        .join("jvm")
        .join("dev")
        .join("generated")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn write(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

#[test]
fn kapt_runs_dagger_and_the_program_uses_what_it_generated() {
    require_e2e!("kapt_runs_dagger_and_the_program_uses_what_it_generated");
    let project = copy_sample("kapt-sample");
    let dir = project.path();

    let output = kargo_in(dir).arg("run").output().expect("run kargo");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "kargo run failed:\n{stdout}\n{stderr}"
    );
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

    let output = kargo_in(dir).arg("build").output().expect("run kargo");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "build should have failed:\n{combined}"
    );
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

    let output = kargo_in(dir).arg("build").output().expect("run kargo");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "build should have failed:\n{combined}"
    );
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
    kargo_in(dir).arg("build").assert().success();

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
    kargo_in(dir).arg("build").assert().success();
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

    let output = kargo_in(dir).arg("run").output().expect("run kargo");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "kargo run failed:\n{stdout}\n{stderr}"
    );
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

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
