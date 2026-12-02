//! Phase 2 of the build: fingerprint the unit, consult the cache, and invoke
//! the compiler when neither says the output is already current.

use std::path::{Path, PathBuf};

use kargo_compiler::buildtools;
use kargo_compiler::diagnostics;
use kargo_compiler::dispatch;
use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, Decision};
use kargo_compiler::plugins;
use kargo_compiler::unit::CompilationUnit;
use kargo_core::lockfile::Lockfile;
use kargo_util::errors::KargoError;
use kargo_util::ui;

use super::annotation_processing;
use super::progress;
use super::Phase;

/// Output from the compilation phase.
pub(super) struct CompilationOutput {
    pub(super) compiled: bool,
    pub(super) main_unit: CompilationUnit,
    /// Whether the build-tools backend is what compiled it, rather than the
    /// launcher it falls back to. The `Finished` line reports this, so it has
    /// to be what happened and not merely what was available.
    pub(super) incremental: bool,
}

/// Compile the main source set, unless it is already current.
pub(super) fn run_main_compilation(phase: Phase<'_>) -> miette::Result<CompilationOutput> {
    let main_unit = assemble_unit(phase);
    let done = compile_if_stale(phase, &main_unit)?;
    Ok(CompilationOutput {
        compiled: done.compiled,
        incremental: done.incremental,
        main_unit,
    })
}

struct Done {
    /// Whether anything was compiled at all.
    compiled: bool,
    /// Whether the build-tools backend did it.
    incremental: bool,
}

/// Describe the main compilation unit: its sources, classpath and arguments.
///
/// `kargo check` type-checks this same unit under a different name, so the two
/// commands cannot disagree about the sources, the classpath or the compiler
/// plugins a project needs.
pub(crate) fn assemble_unit(phase: Phase<'_>) -> CompilationUnit {
    let ctx = phase.ctx;
    let mut compile_classpath = ctx.classpath.compile_jars.clone();
    let kotlin_lib = ctx.preflight.toolchain.home.join("lib");
    for jar_name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS {
        let jar = kotlin_lib.join(jar_name);
        if jar.is_file() && !compile_classpath.iter().any(|p| p.file_name() == jar.file_name()) {
            compile_classpath.push(jar);
        }
    }
    // Last, and only when this build is the Android target's: every
    // `android.*` class the platform provides is compiled against and never
    // packaged, so it belongs behind the project's own dependencies the way a
    // `provided` dependency does. Preflight has already failed the build if
    // the platform is not installed -- and the target is asked as well as the
    // platform, because a multiplatform project declaring `[targets.android]`
    // resolves one while building another.
    if ctx.target.is_android() {
        if let Some(ref platform) = ctx.preflight.android_platform {
            compile_classpath.push(platform.jar.clone());
        }
    }

    let mut compiler_args = ctx.profile.compiler_args.clone();
    detect_compiler_plugins(&ctx.lockfile, &ctx.preflight.toolchain.home, &mut compiler_args);

    let (generated_dirs, generated_files) = collect_generated_sources(&ctx.generated_dir);
    let mut sources = phase.main_sources.to_vec();
    sources.extend(generated_files);

    CompilationUnit {
        name: "main".into(),
        target: ctx.target,
        sources,
        resource_dirs: ctx
            .discovered
            .main_sources
            .iter()
            .flat_map(|ss| ss.resource_dirs.clone())
            .collect(),
        classpath: compile_classpath,
        output_dir: ctx.classes_dir.clone(),
        compiler_args,
        is_test: false,
        generated_sources: generated_dirs,
        processor_jars: phase
            .processors
            .iter()
            .filter_map(|p| phase.cache.get_jar(&p.group, &p.artifact, &p.version, None))
            .collect(),
    }
}

// A unit the fingerprint says is current produces nothing, which is what the
// caller reads as "up-to-date".
fn compile_if_stale(phase: Phase<'_>, unit: &CompilationUnit) -> miette::Result<Done> {
    let ctx = phase.ctx;
    let kotlin_version = ctx.preflight.toolchain.version.to_string();
    let fp_dir = fingerprint::storage_dir(&ctx.project_dir, ctx.target.kebab_name(), &ctx.profile_name);

    let stale = match incremental::check(unit, &fp_dir, &kotlin_version) {
        Decision::UpToDate => {
            ui::detail("main: up-to-date (skipped)");
            // Only under `-v`, because that is the only time a compile that
            // *did* run would have printed them. A skip has to look like the
            // run it stands in for.
            if phase.opts.verbose {
                print_diagnostics(&diagnostics::load(&fp_dir, "main").unwrap_or_default());
            }
            return Ok(Done {
                compiled: false,
                incremental: false,
            });
        }
        Decision::NeedsRebuild(stale) => stale,
    };

    let build_cache = crate::build_cache(&ctx.config);
    if build_cache.restore(&stale.fingerprint, &ctx.classes_dir)? {
        ui::detail("main: restored from cache");
        // The restored classes are not the ones the incremental state
        // describes, and nothing in that state can notice: the next build
        // would compile a delta on top of another build's output.
        buildtools::state::discard(&restore_invalidates(ctx, unit))?;
        incremental::mark_complete(&fp_dir, "main", &stale)?;
        // No record is written: nothing compiled, so there are no diagnostics
        // to keep. `diagnostics::load` checks the fingerprint it was saved
        // against, so an older one cannot be mistaken for this build's.
        return Ok(Done {
            compiled: true,
            incremental: false,
        });
    }

    let invoked = invoke_compiler(phase, unit, &stale.sources)?;
    diagnostics::save(&fp_dir, "main", &stale.fingerprint, &invoked.output.diagnostics)?;
    let _ = build_cache.put(&stale.fingerprint, &ctx.classes_dir);
    incremental::mark_complete(&fp_dir, "main", &stale)?;
    Ok(Done {
        compiled: true,
        incremental: invoked.incremental,
    })
}

struct Invoked {
    output: kargo_compiler::unit::CompilationOutput,
    incremental: bool,
}

// The compile is the longest stretch of a build with nothing on the stream, so
// `progress` names it while it runs.
fn invoke_compiler(phase: Phase<'_>, unit: &CompilationUnit, sources: &[PathBuf]) -> miette::Result<Invoked> {
    let ctx = phase.ctx;
    let (output, incremental) = match compile_incrementally(phase, unit, sources)? {
        Some(output) => (output, true),
        None => {
            let compiler = dispatch::resolve(dispatch::Request {
                target: ctx.target,
                toolchain: ctx.preflight.toolchain.clone(),
                jdk_home: ctx.preflight.jdk.home.clone(),
                java_target: ctx.preflight.java_target.clone(),
                daemon: phase.daemon.cloned(),
            });
            let output = progress::during(phase, &progress_message("Compiling", unit), || {
                compiler.compile(unit, sources, &ctx.env)
            })?;
            (output, false)
        }
    };

    if !output.success {
        print_diagnostics(&output.diagnostics);
        return Err(KargoError::Compilation {
            message: "see the diagnostics above".into(),
        }
        .into());
    }

    if !output.diagnostics.is_empty() && phase.opts.verbose {
        print_diagnostics(&output.diagnostics);
    }

    compile_generated_java(phase, unit)?;
    Ok(Invoked { output, incremental })
}

// `None` means the caller compiles by spawning `kotlinc` -- either because this
// build was never a candidate for the backend, or because the one it was given
// could not run. The second case is a warning rather than an error for the
// reason `backend` provisions optimistically: being the default, the backend
// must never be the thing that fails a build.
fn compile_incrementally(
    phase: Phase<'_>,
    unit: &CompilationUnit,
    sources: &[PathBuf],
) -> miette::Result<Option<kargo_compiler::unit::CompilationOutput>> {
    let ctx = phase.ctx;
    let Some(toolchain) = phase.buildtools else {
        return Ok(None);
    };

    let job = buildtools::Job {
        unit,
        sources,
        java_target: &ctx.preflight.java_target,
        project_dir: &ctx.project_dir,
        profile: &ctx.profile_name,
        kotlin_version: &ctx.preflight.toolchain.version.to_string(),
    };

    let outcome = progress::during(phase, &progress_message("Compiling", unit), || {
        toolchain.compile(job, &ctx.env)
    })?;

    Ok(compiled_or_fallback(outcome))
}

// The warning is the only sign a build took the slow path, so it carries the
// backend's own reason: "it fell back" without a cause is a bug report nobody
// can act on.
fn compiled_or_fallback(outcome: buildtools::Outcome) -> Option<kargo_compiler::unit::CompilationOutput> {
    match outcome {
        buildtools::Outcome::Compiled(output) => Some(output),
        buildtools::Outcome::Unavailable(why) => {
            ui::status_warn(
                "Warning",
                &format!("the build-tools backend could not compile, falling back to kotlinc: {why}"),
            );
            None
        }
    }
}

// The same path the backend compiles against, asked of the same function, so a
// restore cannot leave state behind by discarding somewhere else. Only the path
// is wanted, so there are no sources to name.
fn restore_invalidates(ctx: &crate::BuildContext, unit: &CompilationUnit) -> PathBuf {
    buildtools::Job {
        unit,
        sources: &[],
        java_target: &ctx.preflight.java_target,
        project_dir: &ctx.project_dir,
        profile: &ctx.profile_name,
        kotlin_version: &ctx.preflight.toolchain.version.to_string(),
    }
    .state_dir()
}

// Whatever KAPT generated, which javac has to see after kotlinc.
fn compile_generated_java(phase: Phase<'_>, unit: &CompilationUnit) -> miette::Result<()> {
    let ctx = phase.ctx;
    let kapt_sources = plugins::KaptPaths::new(&ctx.generated_dir).sources;
    if kapt_sources.is_dir() && plugins::walkdir_has_java(&kapt_sources) {
        annotation_processing::compile_kapt_java(&annotation_processing::KaptJavac {
            processors: phase.processors,
            jdk_home: &ctx.preflight.jdk.home,
            generated_dir: &ctx.generated_dir,
            java_source_dir: &kapt_sources,
            classes_dir: &ctx.classes_dir,
            classpath: &unit.classpath,
            java_target: &ctx.preflight.java_target,
        })?;
    }

    Ok(())
}

/// The spinner's message while a unit is compiled or type-checked.
///
/// The count stands in for the position a progress bar would show. One
/// `kotlinc` invocation reports nothing as it goes, so there is no position to
/// track — but the scale of the wait is still worth saying.
pub(crate) fn progress_message(verb: &str, unit: &CompilationUnit) -> String {
    format!("{verb} {} source file(s)...", unit.sources.len())
}

/// Auto-detect Kotlin compiler plugins needed based on resolved dependencies.
pub fn detect_compiler_plugins(lockfile: &Lockfile, kotlin_home: &Path, compiler_args: &mut Vec<String>) {
    let needs_serialization = lockfile
        .package
        .iter()
        .any(|pkg| pkg.group.starts_with("org.jetbrains.kotlinx") && pkg.name.starts_with("kotlinx-serialization"));

    if needs_serialization {
        let plugin_jar = kotlin_home
            .join("lib")
            .join("kotlinx-serialization-compiler-plugin.jar");
        if plugin_jar.is_file() {
            let arg = format!("-Xplugin={}", plugin_jar.to_string_lossy());
            if !compiler_args.contains(&arg) {
                compiler_args.push(arg);
            }
        }
    }
}

pub(super) fn print_diagnostics(diagnostics: &[kargo_compiler::unit::Diagnostic]) {
    for d in diagnostics {
        ui::diagnostic(&diagnostic_line(d));
    }
}

// The `file:line: severity: message` shape editors parse. A diagnostic missing
// its line, or its file as well, drops that much of the prefix rather than
// printing a placeholder an editor would try to jump to.
fn diagnostic_line(d: &kargo_compiler::unit::Diagnostic) -> String {
    use kargo_compiler::unit::DiagnosticSeverity;

    let severity = match d.severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
        DiagnosticSeverity::Info => "info",
    };
    let location = match (&d.file, d.line) {
        (Some(f), Some(l)) => format!("{f}:{l}: "),
        (Some(f), None) => format!("{f}: "),
        _ => String::new(),
    };

    format!("{location}{severity}: {}", d.message)
}

/// Collect generated source directories and individual files for compilation.
/// Returns `(directories, individual_files)`.
///
/// Only includes specific known output directories (ksp/kotlin, ksp/java,
/// kapt/sources) to avoid recursing into KSP2 internal directories
/// (caches, backups) that would cause duplicate declarations.
pub(super) fn collect_generated_sources(generated_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut dirs = Vec::new();
    let mut files = Vec::new();

    let ksp_kotlin = generated_dir.join("ksp").join("kotlin");
    if ksp_kotlin.is_dir() {
        dirs.push(ksp_kotlin);
    }
    let ksp_java = generated_dir.join("ksp").join("java");
    if ksp_java.is_dir() {
        dirs.push(ksp_java);
    }

    let kapt_sources = generated_dir.join("kapt").join("sources");
    if kapt_sources.is_dir() {
        dirs.push(kapt_sources);
    }

    // Top-level files (e.g., BuildConfig.kt) — added individually to avoid
    // recursing into the entire generated_dir.
    if let Ok(entries) = std::fs::read_dir(generated_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|ext| ext == "kt" || ext == "java") {
                files.push(path);
            }
        }
    }

    if dirs.is_empty() && files.is_empty() {
        dirs.push(generated_dir.to_path_buf());
    }

    (dirs, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops_build::tests::fixture;

    #[test]
    fn a_unit_already_marked_complete_is_not_recompiled() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let phase = fixture::phase(&ctx, &cache, &opts);
        let unit = assemble_unit(phase);

        let fp_dir = fingerprint::storage_dir(&ctx.project_dir, "jvm", "dev");
        let kotlin_version = ctx.preflight.toolchain.version.to_string();
        write(&ctx.classes_dir.join("Marker.class"), "");
        if let Decision::NeedsRebuild(stale) = incremental::check(&unit, &fp_dir, &kotlin_version) {
            incremental::mark_complete(&fp_dir, "main", &stale).expect("the fingerprint directory is writable");
        }

        // No compiler exists under the temp dir, so reaching one would fail.
        let done = compile_if_stale(phase, &unit).expect("an up-to-date unit is not recompiled");

        assert!(
            !done.compiled,
            "a unit the fingerprint says is current produces nothing, which is what makes the              build report `up-to-date` instead of a file count"
        );
    }

    /// `import android.os.Bundle` resolves against nothing else, so the
    /// platform JAR has to reach the unit the compiler is handed.
    #[test]
    fn an_android_unit_compiles_against_the_platform_jar() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx = fixture::context(tmp.path(), fixture::manifest(""));
        ctx.target = kargo_core::target::KotlinTarget::Android;
        ctx.preflight.android_platform = Some(kargo_toolchain::sdk::Platform {
            api: 36,
            jar: tmp.path().join("platforms").join("android-36").join("android.jar"),
        });
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();

        let unit = assemble_unit(fixture::phase(&ctx, &cache, &opts));

        assert_eq!(
            unit.classpath.last(),
            ctx.preflight.android_platform.as_ref().map(|p| &p.jar),
            "the platform is compiled against and never packaged, so it goes behind \
             the project's own dependencies: {:?}",
            unit.classpath
        );
    }

    /// A multiplatform project declaring `[targets.android]` resolves a
    /// platform while building its JVM target, and the JVM classpath must not
    /// pick it up.
    #[test]
    fn a_jvm_unit_leaves_the_platform_jar_off_its_classpath() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx = fixture::context(tmp.path(), fixture::manifest(""));
        ctx.preflight.android_platform = Some(kargo_toolchain::sdk::Platform {
            api: 36,
            jar: tmp.path().join("platforms").join("android-36").join("android.jar"),
        });
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();

        let unit = assemble_unit(fixture::phase(&ctx, &cache, &opts));

        assert!(
            !unit.classpath.iter().any(|p| p.ends_with("android.jar")),
            "a JVM target compiles against no Android platform: {:?}",
            unit.classpath
        );
    }

    #[test]
    fn the_unit_names_the_main_source_set_and_its_output() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let source = tmp.path().join("src").join("Main.kt");
        write(&source, "fun main() {}");
        let sources = vec![source.clone()];
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let phase = Phase {
            main_sources: &sources,
            ..fixture::phase(&ctx, &cache, &opts)
        };

        let unit = assemble_unit(phase);

        assert_eq!(unit.name, "main");
        assert!(!unit.is_test, "the main unit must not be built as a test unit");
        assert_eq!(unit.output_dir, ctx.classes_dir);
        assert!(
            unit.sources.contains(&source),
            "the sources handed to the phase have to reach the compiler"
        );
    }

    #[test]
    fn the_unit_compiles_the_generated_sources_alongside_the_written_ones() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let generated = ctx.generated_dir.join("BuildConfig.kt");
        write(&generated, "object BuildConfig");
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let phase = fixture::phase(&ctx, &cache, &opts);

        let unit = assemble_unit(phase);

        assert!(
            unit.sources.contains(&generated),
            "BuildConfig.kt is generated, and nothing references it unless it is compiled"
        );
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    #[test]
    fn collect_generated_sources_picks_the_known_output_dirs_and_top_level_files() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let generated = tmp.path().join("generated");
        write(&generated.join("ksp").join("kotlin").join("Gen.kt"), "");
        write(&generated.join("ksp").join("java").join("Gen.java"), "");
        write(&generated.join("kapt").join("sources").join("Dag.java"), "");
        // KSP2 keeps internal state next to its output; recursing into it would
        // feed the compiler duplicate declarations.
        write(&generated.join("ksp").join("caches").join("state.bin"), "");
        write(&generated.join("BuildConfig.kt"), "");
        write(&generated.join("README.md"), "");

        let (dirs, files) = collect_generated_sources(&generated);

        assert_eq!(
            dirs,
            vec![
                generated.join("ksp").join("kotlin"),
                generated.join("ksp").join("java"),
                generated.join("kapt").join("sources"),
            ],
            "only the three known output roots are passed to the compiler"
        );
        assert_eq!(
            files,
            vec![generated.join("BuildConfig.kt")],
            "a top-level generated source is added as a file, and README.md is not a source"
        );
    }

    #[test]
    fn collect_generated_sources_falls_back_to_the_whole_dir_when_empty() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let generated = tmp.path().join("generated");
        std::fs::create_dir_all(&generated).expect("the temp dir is writable");

        let (dirs, files) = collect_generated_sources(&generated);

        assert_eq!(
            dirs,
            vec![generated],
            "with nothing recognised the directory itself is the input"
        );
        assert!(files.is_empty(), "no individual files were found");
    }

    #[test]
    fn the_progress_message_carries_the_verb_and_the_scale_of_the_wait() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let sources = vec![tmp.path().join("A.kt"), tmp.path().join("B.kt")];
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let phase = Phase {
            main_sources: &sources,
            ..fixture::phase(&ctx, &cache, &opts)
        };

        let unit = assemble_unit(phase);

        assert_eq!(
            progress_message("Type-checking", &unit),
            "Type-checking 2 source file(s)...",
            "the count is the only scale a single opaque `kotlinc` invocation can report"
        );
    }

    #[test]
    fn a_diagnostic_line_carries_the_location_the_severity_and_the_message() {
        use kargo_compiler::unit::{Diagnostic, DiagnosticSeverity};

        let line = diagnostic_line(&Diagnostic {
            severity: DiagnosticSeverity::Error,
            message: "unresolved reference".into(),
            file: Some("Main.kt".into()),
            line: Some(7),
        });

        assert_eq!(
            line, "Main.kt:7: error: unresolved reference",
            "editors parse this shape to jump to the failure"
        );
    }

    #[test]
    fn a_diagnostic_without_a_line_keeps_only_its_file() {
        use kargo_compiler::unit::{Diagnostic, DiagnosticSeverity};

        let line = diagnostic_line(&Diagnostic {
            severity: DiagnosticSeverity::Warning,
            message: "unused variable".into(),
            file: Some("Main.kt".into()),
            line: None,
        });

        assert_eq!(
            line, "Main.kt: warning: unused variable",
            "a zero placeholder would send an editor to the wrong line"
        );
    }

    #[test]
    fn a_diagnostic_with_no_location_is_just_the_severity_and_message() {
        use kargo_compiler::unit::{Diagnostic, DiagnosticSeverity};

        let line = diagnostic_line(&Diagnostic {
            severity: DiagnosticSeverity::Info,
            message: "note".into(),
            file: None,
            line: None,
        });

        assert_eq!(line, "info: note", "no file means no location prefix at all");
    }

    #[test]
    fn a_compiled_outcome_is_the_one_the_build_uses() {
        let outcome = buildtools::Outcome::Compiled(kargo_compiler::unit::CompilationOutput {
            classes_dir: std::path::PathBuf::from("/out"),
            success: true,
            diagnostics: vec![],
        });

        let output = compiled_or_fallback(outcome).expect("the backend compiled");

        assert_eq!(
            output.classes_dir,
            std::path::Path::new("/out"),
            "the backend's own output is what packaging and the cache read"
        );
    }

    #[test]
    fn an_unavailable_backend_hands_the_compile_back() {
        let outcome = buildtools::Outcome::Unavailable("NoClassDefFoundError: a/b/C".to_string());

        assert!(
            compiled_or_fallback(outcome).is_none(),
            "`None` is what sends the caller to kotlinc; an error would fail a build that can              still be built"
        );
    }
}
