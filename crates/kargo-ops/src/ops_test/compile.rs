//! Compiling the test source set against the main output.
//!
//! The test unit's classpath is the main classes plus the test-scope jars plus
//! the kotlin-test runtime, which is why it is assembled here rather than
//! reused from the build.

use std::path::PathBuf;

use kargo_compiler::build_cache::BuildCache;
use kargo_compiler::dispatch::CompilerDispatch;
use kargo_compiler::env::BuildEnv;
use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, IncrementalDecision};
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
        IncrementalDecision::UpToDate => {
            ui::detail("test: up-to-date (skipped)");
            return Ok(());
        }
        IncrementalDecision::NeedsRebuild(fp) => fp,
    };

    let build_cache = BuildCache::new(BuildCache::default_path(), None);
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
    let env = BuildEnv::new(
        &build.manifest,
        session.project_dir,
        &build.build_dir,
        build.target.kebab_name(),
        &build.profile_name,
        &build.preflight.toolchain.version.to_string(),
        &build.preflight.toolchain.home,
        session.jobs,
    );

    let compiler = CompilerDispatch::resolve(
        build.target,
        build.preflight.toolchain.clone(),
        build.preflight.jdk.home.clone(),
        build.preflight.java_target.clone(),
    );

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
