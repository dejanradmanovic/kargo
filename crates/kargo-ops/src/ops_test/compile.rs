//! Compiling the test source set against the main output.
//!
//! The test unit's classpath is the main classes plus the test-scope jars plus
//! the kotlin-test runtime, which is why it is assembled here rather than
//! reused from the build.

use std::path::PathBuf;

use kargo_compiler::dispatch;
use kargo_compiler::env::BuildEnv;
use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, Decision};
use kargo_compiler::unit::{CompilationUnit, DiagnosticSeverity};
use kargo_util::errors::KargoError;
use kargo_util::ui;

use super::Session;

/// The kotlin-test runtime jars, which ship beside the stdlib rather than
/// being resolved as dependencies.
const KOTLIN_TEST_JARS: [&str; 3] = ["kotlin-test.jar", "kotlin-test-junit5.jar", "kotlin-test-junit.jar"];

/// Every jar the test code compiles and runs against, in classpath order.
pub(super) fn test_runtime_jars(session: &Session<'_>) -> Vec<PathBuf> {
    let build = session.build;
    let mut jars = vec![build.classes_dir.clone()];

    let generated = build.build_dir.join("generated");
    for subdir in &["ksp/classes", "kapt/classes"] {
        let dir = generated.join(subdir);
        if dir.is_dir() {
            jars.push(dir);
        }
    }

    jars.extend(build.classpath.test_jars.clone());

    for name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS
        .iter()
        .chain(&KOTLIN_TEST_JARS)
    {
        let jar = session.kotlin_lib().join(name);
        if jar.is_file() && !jars.iter().any(|p| p.file_name() == jar.file_name()) {
            jars.push(jar);
        }
    }

    if let Some(ref junit) = session.junit_standalone {
        jars.push(junit.clone());
    }

    jars
}

/// Describe the test compilation unit.
pub(super) fn assemble_unit(session: &Session<'_>, sources: Vec<PathBuf>) -> CompilationUnit {
    let build = session.build;
    let profile = build
        .manifest
        .profile
        .get(&build.profile_name)
        .cloned()
        .unwrap_or_else(kargo_core::profile::Profile::dev);

    let mut compiler_args = profile.compiler_args.clone();
    crate::ops_build::detect_compiler_plugins(&build.lockfile, &build.preflight.toolchain.home, &mut compiler_args);

    CompilationUnit {
        name: "test".into(),
        target: build.target,
        sources,
        resource_dirs: build
            .discovered
            .test_sources
            .iter()
            .flat_map(|ss| ss.resource_dirs.clone())
            .collect(),
        classpath: test_runtime_jars(session),
        output_dir: session.test_classes_dir.clone(),
        compiler_args,
        is_test: true,
        generated_sources: vec![],
        processor_jars: vec![],
    }
}

/// Bring the test classes up to date, unless the fingerprint says they are.
pub(super) fn compile_if_stale(session: &Session<'_>, unit: &CompilationUnit) -> miette::Result<()> {
    let build = session.build;
    let kotlin_version = build.preflight.toolchain.version.to_string();
    let fp_dir = fingerprint::storage_dir(session.project_dir, build.target.kebab_name(), &build.profile_name);

    let fingerprint = match incremental::check(unit, &fp_dir, &kotlin_version) {
        Decision::UpToDate => {
            ui::detail("test: up-to-date (skipped)");
            return Ok(());
        }
        Decision::NeedsRebuild(fp) => fp,
    };

    let build_cache = crate::build_cache(&session.config);
    if build_cache.restore(&fingerprint, &session.test_classes_dir)? {
        ui::detail("test: restored from cache");
        return incremental::mark_complete(&fp_dir, "test", &fingerprint, unit, &kotlin_version);
    }

    invoke_compiler(session, unit)?;
    incremental::mark_complete(&fp_dir, "test", &fingerprint, unit, &kotlin_version)?;
    let _ = build_cache.put(&fingerprint, &session.test_classes_dir);
    Ok(())
}

/// Compile the unit, reporting the compiler's own diagnostics on failure.
fn invoke_compiler(session: &Session<'_>, unit: &CompilationUnit) -> miette::Result<()> {
    let build = session.build;
    let env = BuildEnv::new(&kargo_compiler::env::BuildFacts {
        manifest: &build.manifest,
        project_root: session.project_dir,
        build_dir: &build.build_dir,
        target_name: build.target.kebab_name(),
        profile: &build.profile_name,
        kotlin_version: &build.preflight.toolchain.version.to_string(),
        toolchain_dir: &build.preflight.toolchain.home,
        jobs: session.config.build.jobs,
    });

    let compiler = dispatch::resolve(dispatch::Request {
        target: build.target,
        toolchain: build.preflight.toolchain.clone(),
        jdk_home: build.preflight.jdk.home.clone(),
        java_target: build.preflight.java_target.clone(),
        daemon: session.daemon.clone(),
    });

    let output = compiler.compile(unit, &env)?;
    if output.success {
        return Ok(());
    }

    for d in &output.diagnostics {
        let severity = match d.severity {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warning",
            DiagnosticSeverity::Info => "info",
        };
        ui::diagnostic(&format!("{severity}: {}", d.message));
    }

    Err(KargoError::Compilation {
        message: "the test sources failed to compile".into(),
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_carries_the_profiles_compiler_arguments() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut build = build_result(tmp.path(), vec![]);
        build.manifest = kargo_core::manifest::Manifest::parse_toml(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\
             [profile.dev]\ncompiler-args = [\"-Xcontext-receivers\"]\n",
        )
        .expect("the fixture parses");
        let session = session(tmp.path(), &build);

        let unit = assemble_unit(&session, vec![]);

        assert!(
            unit.compiler_args.contains(&"-Xcontext-receivers".to_string()),
            "a compiler flag the profile asks for applies to the tests too, got: {:?}",
            unit.compiler_args
        );
    }

    #[test]
    fn a_unit_already_marked_complete_is_not_compiled_again() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);
        let unit = assemble_unit(&session, vec![]);

        let fp_dir = kargo_compiler::fingerprint::storage_dir(tmp.path(), "jvm", "dev");
        let kotlin_version = build.preflight.toolchain.version.to_string();
        std::fs::create_dir_all(&session.test_classes_dir).expect("the temp dir is writable");
        std::fs::write(session.test_classes_dir.join("Marker.class"), "").expect("the temp dir is writable");
        let decision = kargo_compiler::incremental::check(&unit, &fp_dir, &kotlin_version);
        if let kargo_compiler::incremental::Decision::NeedsRebuild(fp) = decision {
            kargo_compiler::incremental::mark_complete(&fp_dir, "test", &fp, &unit, &kotlin_version)
                .expect("the fingerprint directory is writable");
        }

        // No compiler exists under the temp dir, so reaching one would fail.
        compile_if_stale(&session, &unit).expect("an up-to-date unit is not recompiled");
    }

    #[test]
    fn recompiling_main_makes_the_test_unit_stale() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);
        let unit = assemble_unit(&session, vec![]);
        let fp_dir = kargo_compiler::fingerprint::storage_dir(tmp.path(), "jvm", "dev");
        let kotlin_version = build.preflight.toolchain.version.to_string();

        let main_class = build.classes_dir.join("GreeterKt.class");
        std::fs::create_dir_all(&build.classes_dir).expect("the temp dir is writable");
        std::fs::write(&main_class, "greet(String)").expect("the temp dir is writable");
        std::fs::create_dir_all(&session.test_classes_dir).expect("the temp dir is writable");
        std::fs::write(session.test_classes_dir.join("GreeterTest.class"), "").expect("the temp dir is writable");
        let decision = kargo_compiler::incremental::check(&unit, &fp_dir, &kotlin_version);
        let kargo_compiler::incremental::Decision::NeedsRebuild(fp) = decision else {
            panic!("a unit with no markers yet has to be built");
        };
        kargo_compiler::incremental::mark_complete(&fp_dir, "test", &fp, &unit, &kotlin_version)
            .expect("the fingerprint directory is writable");

        // Only main's output changes: no test source is touched, which is the
        // shape of the normal edit-main-and-rerun loop (kargo#216).
        std::fs::write(&main_class, "greet(String, Boolean)").expect("the temp dir is writable");

        assert!(
            matches!(
                kargo_compiler::incremental::check(&unit, &fp_dir, &kotlin_version),
                kargo_compiler::incremental::Decision::NeedsRebuild(_)
            ),
            "the test classes are compiled against main's output, so a changed main has to \
             recompile them rather than run them against it"
        );
    }
    use crate::ops_test::tests::fixture::{build_result, session};

    #[test]
    fn the_test_classpath_starts_at_the_main_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);

        let jars = test_runtime_jars(&session);

        assert_eq!(
            jars.first(),
            Some(&build.classes_dir),
            "test code is compiled against the main output, so it comes first"
        );
    }

    #[test]
    fn the_test_classpath_carries_the_test_scope_jars() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let junit = tmp.path().join("junit.jar");
        let build = build_result(tmp.path(), vec![junit.clone()]);
        let session = session(tmp.path(), &build);

        assert!(
            test_runtime_jars(&session).contains(&junit),
            "a test-scope dependency has to reach the test compile"
        );
    }

    #[test]
    fn the_annotation_processors_output_is_on_the_test_classpath() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);
        let generated = build.build_dir.join("generated").join("ksp").join("classes");
        std::fs::create_dir_all(&generated).expect("the temp dir is writable");

        assert!(
            test_runtime_jars(&session).contains(&generated),
            "a test referring to generated code cannot compile without it"
        );
    }

    #[test]
    fn the_fetched_launcher_joins_the_test_classpath() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let mut session = session(tmp.path(), &build);
        let launcher = tmp.path().join("junit-platform-console-standalone.jar");
        session.junit_standalone = Some(launcher.clone());

        assert!(
            test_runtime_jars(&session).contains(&launcher),
            "the annotations the launcher provides have to be on the compile path too"
        );
    }

    #[test]
    fn the_unit_is_marked_as_a_test_unit_and_writes_to_the_test_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);
        let source = tmp.path().join("AppTest.kt");

        let unit = assemble_unit(&session, vec![source.clone()]);

        assert!(unit.is_test, "the compiler treats a test unit differently");
        assert_eq!(unit.output_dir, session.test_classes_dir);
        assert_eq!(unit.sources, vec![source]);
    }
}
