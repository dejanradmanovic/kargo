//! Operation: build the project (resolve, fetch, compile, link).
//!
//! `build` is the orchestration only. Each phase it drives owns a module:
//! [`annotation_processing`] runs KSP and KAPT, [`compile`] fingerprints and
//! invokes the compiler, [`package`] copies resources and builds the jar,
//! [`buildconfig`] generates `BuildConfig.kt`, and [`ap_cache`] decides
//! whether annotation processing can be skipped at all.

mod annotation_processing;
mod ap_cache;
mod buildconfig;
mod compile;
mod package;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kargo_compiler::plugins;
use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_core::lockfile::Lockfile;
use kargo_core::manifest::Manifest;
use kargo_core::target::KotlinTarget;
use kargo_util::ui;

use crate::ops_setup;

pub use compile::detect_compiler_plugins;

/// Options for a build invocation.
#[derive(Default)]
pub struct BuildOptions {
    /// Target to build; the manifest's first target when absent.
    pub target: Option<String>,
    /// Profile to build; `dev`, or `release` when `release` is set.
    pub profile: Option<String>,
    /// Build the `release` profile.
    pub release: bool,
    /// Print the preflight summary and the compiler's own warnings.
    pub verbose: bool,
    /// Print a timing breakdown after the build.
    pub timings: bool,
    /// Resolve from the local cache only, reaching no repository.
    pub offline: bool,
    /// Suppress non-error output (used by `kargo run` / `kargo test`).
    pub quiet: bool,
}

/// Result of a build operation, carrying enough context for downstream ops.
pub struct BuildResult {
    /// The target that was built.
    pub target: KotlinTarget,
    /// The profile that was built.
    pub profile_name: String,
    /// Root of this target and profile's build output.
    pub build_dir: PathBuf,
    /// Where the compiler wrote its classes.
    pub classes_dir: PathBuf,
    /// Path to the packaged output JAR, if produced.
    pub output_jar: Option<PathBuf>,
    /// Whether the build completed. A failure is reported as an error
    /// instead, so a returned result is never `false` today.
    pub success: bool,
    /// Manifest loaded during build (avoids re-parsing in test/run).
    pub manifest: Manifest,
    /// Lockfile loaded during build (avoids re-parsing in test/run).
    pub lockfile: Lockfile,
    /// Preflight result (toolchain info) for reuse.
    pub preflight: crate::ops_setup::PreflightResult,
    /// Assembled classpath for reuse by run/test.
    pub classpath: kargo_compiler::classpath::Classpath,
    /// Discovered source sets for reuse by test.
    pub discovered: kargo_compiler::source_set_discovery::DiscoveredSources,
}

/// What a build phase needs beyond the context it was loaded with.
///
/// Grouped because all five travel together through every phase, and a phase
/// handed a different set than its neighbours would be working on a different
/// build.
#[derive(Clone, Copy)]
pub(super) struct Phase<'a> {
    pub(super) ctx: &'a crate::BuildContext,
    pub(super) processors: &'a [plugins::ProcessorInfo],
    pub(super) main_sources: &'a [PathBuf],
    pub(super) cache: &'a kargo_maven::cache::LocalCache,
    pub(super) opts: &'a BuildOptions,
}

/// Run the full build pipeline.
pub async fn build(project_dir: &Path, opts: &BuildOptions) -> miette::Result<BuildResult> {
    let start = Instant::now();

    let ctx = crate::BuildContext::load(
        project_dir,
        opts.target.as_deref(),
        opts.profile.as_deref(),
        opts.release,
    )
    .await?;

    if opts.verbose {
        ops_setup::print_preflight_summary(&ctx.preflight);
        ui::blank();
    }

    if !opts.quiet {
        ui::status(
            "Compiling",
            &format!(
                "{} v{} ({} {})",
                ctx.manifest.package.name, ctx.manifest.package.version, ctx.target, ctx.profile_name
            ),
        );
    }

    let kotlin_dirs: Vec<PathBuf> = ctx
        .discovered
        .main_sources
        .iter()
        .flat_map(|ss| ss.kotlin_dirs.clone())
        .collect();
    let main_sources = collect_kotlin_files(&kotlin_dirs);

    if main_sources.is_empty() {
        ui::status_warn("Warning", "no Kotlin source files to compile");
        return Ok(result_of(ctx, None));
    }

    buildconfig::generate_build_config(&ctx, &ctx.profile_name.clone())?;

    let cache = kargo_maven::cache::LocalCache::new(project_dir);
    let processors = plugins::detect_processors(&ctx.manifest, &cache);
    let phase = Phase {
        ctx: &ctx,
        processors: &processors,
        main_sources: &main_sources,
        cache: &cache,
        opts,
    };

    annotation_processing::run_annotation_processing(phase, &kotlin_dirs).await?;
    let compilation = compile::run_main_compilation(phase)?;
    let output_jar = package::package_output(&ctx, compilation.compiled)?;

    if !opts.quiet {
        report_outcome(phase, &compilation, output_jar.as_deref(), start.elapsed());
    }

    Ok(result_of(ctx, output_jar))
}

/// Assemble the result, handing the context's owned fields to the caller.
///
/// `build` returns before compiling when there is nothing to compile, and the
/// two exits must agree on what they hand back.
fn result_of(ctx: crate::BuildContext, output_jar: Option<PathBuf>) -> BuildResult {
    BuildResult {
        target: ctx.target,
        profile_name: ctx.profile_name,
        build_dir: ctx.build_dir,
        classes_dir: ctx.classes_dir,
        output_jar,
        success: true,
        manifest: ctx.manifest,
        lockfile: ctx.lockfile,
        preflight: ctx.preflight,
        classpath: ctx.classpath,
        discovered: ctx.discovered,
    }
}

/// The closing lines of a build: what was done, where the jar landed, timings.
fn report_outcome(
    phase: Phase<'_>,
    compilation: &compile::CompilationOutput,
    output_jar: Option<&Path>,
    elapsed: Duration,
) {
    let what = if compilation.compiled {
        format!("{} source file(s)", compilation.main_unit.sources.len())
    } else {
        "up-to-date".to_string()
    };
    ui::status(
        "Finished",
        &format!(
            "{what} [{} {}] in {:.2}s",
            phase.ctx.target,
            phase.ctx.profile_name,
            elapsed.as_secs_f64()
        ),
    );

    if let Some(jar) = output_jar {
        ui::status_info("Output", &jar.display().to_string());
    }

    if phase.opts.timings {
        ui::note("timing breakdown:");
        ui::note(&format!("  total: {:.2}s", elapsed.as_secs_f64()));
    }
}
