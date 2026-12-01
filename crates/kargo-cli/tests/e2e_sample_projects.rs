//! End-to-end builds of the sample projects in `tests/projects/`.
//!
//! `kargo build` on a real project is the thing users actually do, and nothing
//! else in the suite covers it: every other target either parses manifests or
//! drives the CLI against a scratch directory with no sources to compile.
//! These tests resolve from Maven Central, download a Kotlin toolchain, run
//! the compiler, and then look at what landed on disk — the artifacts, the
//! lockfile, the program's own output.
//!
//! That makes them opt-in, like the annotation-processing suite next door: set
//! `KARGO_E2E=1` to run them, and `cargo test` otherwise skips them with a
//! note. CI runs them on one leg (see the `e2e` job in `.github/workflows/ci.yml`).
//!
//! Annotation processing has its own target, `e2e_annotation_processing`. This
//! one stays on the plain build path, plus the KSP sample's run and test, so a
//! failure here points at the build pipeline rather than at a processor.

#[macro_use]
mod support;

use support::{
    appears_while_running, copy_sample, generated, jar_entries, jar_entry_text, kargo_ok, kargo_spawn, kill_tree,
    lockfile_text, read, samples_dir, variant_dir, walk, write,
};

/// Every sample under `tests/projects/`. The lockfile check covers all of
/// them; the build checks pick the ones that are not already built by
/// `e2e_annotation_processing`.
const SAMPLES: [&str; 4] = ["jvm-sample", "ksp-sample", "kapt-sample", "mixed-ap-sample"];

#[test]
fn jvm_sample_builds_runs_and_tests() {
    require_e2e!("jvm_sample_builds_runs_and_tests");
    let project = copy_sample("jvm-sample");
    let dir = project.path();

    let build = kargo_ok(dir, &["build"]);
    assert!(
        build.combined().contains("jvm-sample-0.1.0.jar"),
        "the build did not name the jar it wrote:\n{}",
        build.combined()
    );

    let jar = variant_dir(dir, "dev").join("output").join("jvm-sample-0.1.0.jar");
    assert!(jar.is_file(), "no jar at {}", jar.display());

    // The jar is the deliverable, so assert on its contents rather than on the
    // loose class files: compiled code, the resource directory, and a manifest
    // naming the entry point, which is what makes it runnable.
    let entries = jar_entries(&jar);
    for expected in [
        "com/example/MainKt.class",
        "com/example/BuildConfig.class",
        "application.properties",
    ] {
        assert!(
            entries.iter().any(|e| e == expected),
            "jar is missing {expected}, has: {entries:?}"
        );
    }
    let manifest = jar_entry_text(&jar, "META-INF/MANIFEST.MF");
    assert!(
        manifest.contains("Main-Class: com.example.MainKt"),
        "the jar manifest does not name the entry point:\n{manifest}"
    );

    let run = kargo_ok(dir, &["run"]);
    assert!(
        run.stdout.contains("Hello, jvm-sample!"),
        "the program did not print its greeting:\n{}",
        run.stdout
    );

    let test = kargo_ok(dir, &["test"]);
    let output = test.combined();
    assert!(
        output.contains("3 tests successful"),
        "the sample's three tests did not all run:\n{output}"
    );
    assert!(output.contains("0 tests failed"), "a sample test failed:\n{output}");
}

#[test]
fn rebuilding_an_untouched_project_recompiles_nothing() {
    require_e2e!("rebuilding_an_untouched_project_recompiles_nothing");
    let project = copy_sample("jvm-sample");
    let dir = project.path();

    kargo_ok(dir, &["build"]);

    let again = kargo_ok(dir, &["build"]);
    assert!(
        again.combined().contains("up-to-date"),
        "a second build of an unchanged project recompiled:\n{}",
        again.combined()
    );

    // Editing a source has to defeat that: a fingerprint that never
    // invalidates is indistinguishable from a working cache until it ships.
    let main = dir
        .join("src")
        .join("main")
        .join("kotlin")
        .join("com")
        .join("example")
        .join("Main.kt");
    let edited = read(&main).replace("jvm-sample", "rebuilt-sample");
    write(&main, &edited);

    let after_edit = kargo_ok(dir, &["build"]);
    assert!(
        !after_edit.combined().contains("up-to-date"),
        "an edited source was served from the build cache:\n{}",
        after_edit.combined()
    );
    let run = kargo_ok(dir, &["run"]);
    assert!(
        run.stdout.contains("Hello, rebuilt-sample!"),
        "the rebuilt program still prints the old greeting:\n{}",
        run.stdout
    );
}

#[test]
fn a_release_build_lands_beside_the_dev_build() {
    require_e2e!("a_release_build_lands_beside_the_dev_build");
    let project = copy_sample("jvm-sample");
    let dir = project.path();

    kargo_ok(dir, &["build"]);
    kargo_ok(dir, &["build", "--release"]);

    for profile in ["dev", "release"] {
        let jar = variant_dir(dir, profile).join("output").join("jvm-sample-0.1.0.jar");
        assert!(jar.is_file(), "the {profile} jar is missing at {}", jar.display());
    }

    // `clean` with no variant takes the whole tree, including both profiles.
    kargo_ok(dir, &["clean"]);
    assert!(!dir.join("build").exists(), "clean left the build directory behind");
}

#[test]
fn ksp_sample_builds_runs_and_tests_against_the_generated_module() {
    require_e2e!("ksp_sample_builds_runs_and_tests_against_the_generated_module");
    let project = copy_sample("ksp-sample");
    let dir = project.path();

    kargo_ok(dir, &["build"]);

    // Koin's processor writes the module Main.kt imports, so a build that
    // produced no Kotlin here cannot have produced a working program either.
    let ksp_kotlin = generated(dir).join("ksp").join("kotlin");
    let generated_kotlin: Vec<_> = walk(&ksp_kotlin)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|ext| ext == "kt"))
        .collect();
    assert!(
        !generated_kotlin.is_empty(),
        "KSP generated nothing into {}",
        ksp_kotlin.display()
    );

    // And the generated Kotlin has to reach the compiler, not just the disk.
    let compiled_generated: Vec<_> = walk(
        &variant_dir(dir, "dev")
            .join("classes")
            .join("org")
            .join("koin")
            .join("ksp")
            .join("generated"),
    );
    assert!(
        !compiled_generated.is_empty(),
        "the generated Koin module was written but never compiled"
    );

    // The GitHub search in `main` is allowed to fail — it is unauthenticated
    // and rate-limited, and the program catches that itself — so assert on the
    // header, which only prints once Koin has resolved AppConfig through the
    // generated module.
    let run = kargo_ok(dir, &["run"]);
    assert!(
        run.stdout.contains("=== ksp-sample v0.1.0 ==="),
        "the program did not start up against the generated module:\n{}",
        run.stdout
    );

    let test = kargo_ok(dir, &["test"]);
    let output = test.combined();
    assert!(output.contains("0 tests failed"), "a sample test failed:\n{output}");
    assert!(
        output.contains("3 tests successful"),
        "the sample's three tests did not all run:\n{output}"
    );
}

/// kargo#187: a program that does not exit on its own used to print nothing.
///
/// `run` captured both of the child's pipes and relayed them once it had
/// exited, so a server's log accumulated in Kargo's memory for as long as the
/// server was up and was lost with it. The service is asked for a port nobody
/// else is likely to hold, and the whole tree is killed afterwards: a sample
/// that keeps serving would outlive the test that started it.
#[test]
fn ktor_sample_streams_a_servers_log_while_it_is_up() {
    require_e2e!("ktor_sample_streams_a_servers_log_while_it_is_up");
    let project = copy_sample("ktor-sample");
    let dir = project.path();

    // Built first, so what the assertion waits on is the service starting
    // rather than a cold compile.
    kargo_ok(dir, &["build"]);

    let log = dir.join("run.log");
    let mut server = kargo_spawn(dir, &["run"], &[("PORT", "18087")], &log);
    let streamed = appears_while_running(&mut server, &log, "Responding at");
    let written = read(&log);
    kill_tree(&mut server);

    assert!(
        streamed,
        "the service never said it was listening while it was up, which is the          whole symptom: a server under `kargo run` looks hung. The log held:
{written}"
    );
}

#[test]
fn every_sample_regenerates_its_committed_lockfile() {
    require_e2e!("every_sample_regenerates_its_committed_lockfile");

    for sample in SAMPLES {
        let project = copy_sample(sample);
        let dir = project.path();
        let lockfile = dir.join("Kargo.lock");

        kargo_ok(dir, &["lock"]);
        let regenerated = lockfile_text(&lockfile);

        let committed = lockfile_text(&samples_dir().join(sample).join("Kargo.lock"));
        assert_eq!(
            regenerated, committed,
            "resolving {sample} no longer reproduces its committed lockfile; \
             if the change is intended, commit the new tests/projects/{sample}/Kargo.lock"
        );

        // Resolution feeding its own output back in has to be a fixed point:
        // a lockfile that churns on every `kargo lock` makes every build
        // non-reproducible and every diff noise.
        kargo_ok(dir, &["lock"]);
        assert_eq!(
            lockfile_text(&lockfile),
            regenerated,
            "locking {sample} twice produced two different lockfiles"
        );
    }
}
