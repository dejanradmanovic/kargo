//! Operation: build the project (resolve, fetch, compile, link).
//!
//! Orchestrates the full build pipeline: preflight -> lockfile -> source discovery ->
//! classpath assembly -> KSP/KAPT -> compilation -> resource copy.
//!
//! The pipeline is split into three phases:
//! - [`run_annotation_processing`] — KSP/KAPT pre-build
//! - [`run_main_compilation`] — fingerprinting, incremental check, kotlinc + javac
//! - [`package_output`] — resource copy, JAR packaging

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use kargo_compiler::build_cache::BuildCache;
use kargo_compiler::dispatch::CompilerDispatch;
use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, IncrementalDecision};
use kargo_compiler::plugins;
use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_compiler::unit::CompilationUnit;
use kargo_compiler::unit_graph::UnitGraph;
use kargo_core::lockfile::Lockfile;
use kargo_core::manifest::Manifest;
use kargo_core::target::KotlinTarget;
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::ops_setup;

/// Options for a build invocation.
#[derive(Default)]
pub struct BuildOptions {
    pub target: Option<String>,
    pub profile: Option<String>,
    pub release: bool,
    pub verbose: bool,
    pub timings: bool,
    pub offline: bool,
    /// Suppress non-error output (used by `kargo run` / `kargo test`).
    pub quiet: bool,
}

/// Result of a build operation, carrying enough context for downstream ops.
pub struct BuildResult {
    pub target: KotlinTarget,
    pub profile_name: String,
    pub build_dir: PathBuf,
    pub classes_dir: PathBuf,
    /// Path to the packaged output JAR, if produced.
    pub output_jar: Option<PathBuf>,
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

/// Output from the compilation phase.
struct CompilationOutput {
    compiled: bool,
    main_unit: CompilationUnit,
}

/// Run the full build pipeline.
pub async fn build(project_dir: &Path, opts: &BuildOptions) -> miette::Result<BuildResult> {
    let start = Instant::now();
    use kargo_util::ui::status;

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

    let target = ctx.target;
    let profile_name = ctx.profile_name.clone();

    if !opts.quiet {
        status(
            "Compiling",
            &format!(
                "{} v{} ({} {})",
                ctx.manifest.package.name, ctx.manifest.package.version, target, profile_name
            ),
        );
    }

    // Collect main source files
    let mut all_kotlin_dirs: Vec<PathBuf> = Vec::new();
    for ss in &ctx.discovered.main_sources {
        all_kotlin_dirs.extend(ss.kotlin_dirs.clone());
    }
    let main_sources = collect_kotlin_files(&all_kotlin_dirs);

    if main_sources.is_empty() {
        ui::status_warn("Warning", "no Kotlin source files to compile");
        return Ok(BuildResult {
            target,
            profile_name,
            build_dir: ctx.build_dir.clone(),
            classes_dir: ctx.classes_dir.clone(),
            output_jar: None,
            success: true,
            manifest: ctx.manifest,
            lockfile: ctx.lockfile,
            preflight: ctx.preflight,
            classpath: ctx.classpath,
            discovered: ctx.discovered,
        });
    }

    // Generate BuildConfig.kt
    generate_build_config(&ctx, &profile_name)?;

    // Phase 1: Annotation processing
    let cache = kargo_maven::cache::LocalCache::new(project_dir);
    let processors = plugins::detect_processors(&ctx.manifest, &cache);

    run_annotation_processing(
        &ctx,
        &processors,
        &main_sources,
        &all_kotlin_dirs,
        &cache,
        opts,
    )
    .await?;

    // Phase 2: Main compilation
    let comp_output = run_main_compilation(&ctx, &processors, &main_sources, &cache, opts)?;

    if !comp_output.compiled && !comp_output.main_unit.sources.is_empty() {
        // Check for failed build
    }

    // Phase 3: Package output
    let output_jar = package_output(&ctx, comp_output.compiled)?;

    // Print summary
    if !opts.quiet {
        let elapsed = start.elapsed();
        let file_count = comp_output.main_unit.sources.len();
        if comp_output.compiled {
            status(
                "Finished",
                &format!(
                    "{file_count} source file(s) [{} {}] in {:.2}s",
                    target,
                    profile_name,
                    elapsed.as_secs_f64()
                ),
            );
        } else {
            status(
                "Finished",
                &format!(
                    "up-to-date [{} {}] in {:.2}s",
                    target,
                    profile_name,
                    elapsed.as_secs_f64()
                ),
            );
        }

        if let Some(ref jar) = output_jar {
            ui::status_info("Output", &jar.display().to_string());
        }

        if opts.timings {
            ui::note("timing breakdown:");
            ui::note(&format!("  total: {:.2}s", elapsed.as_secs_f64()));
        }
    }

    Ok(BuildResult {
        target,
        profile_name,
        build_dir: ctx.build_dir.clone(),
        classes_dir: ctx.classes_dir.clone(),
        output_jar,
        success: true,
        manifest: ctx.manifest,
        lockfile: ctx.lockfile,
        preflight: ctx.preflight,
        classpath: ctx.classpath,
        discovered: ctx.discovered,
    })
}

// ---------------------------------------------------------------------------
// Phase 1: Annotation processing (KSP/KAPT)
// ---------------------------------------------------------------------------

async fn run_annotation_processing(
    ctx: &crate::BuildContext,
    processors: &[plugins::ProcessorInfo],
    main_sources: &[PathBuf],
    all_kotlin_dirs: &[PathBuf],
    cache: &kargo_maven::cache::LocalCache,
    opts: &BuildOptions,
) -> miette::Result<()> {
    use kargo_util::ui::status;

    if processors.is_empty() {
        return Ok(());
    }

    let ap_fp_dir =
        fingerprint::storage_dir(&ctx.project_dir, ctx.target.kebab_name(), &ctx.profile_name);
    let decision = annotation_processing_decision(
        main_sources,
        processors,
        cache,
        &ctx.project_dir,
        &ctx.generated_dir,
        &ap_fp_dir,
    );

    let changed_files = match decision {
        ApDecision::UpToDate => {
            ui::detail("annotation processing: up-to-date (skipped)");
            return Ok(());
        }
        ApDecision::FullRun => None,
        ApDecision::Incremental(files) => Some(files),
    };

    plugins::ensure_processor_jars(processors, cache).await?;

    // KSP pre-build
    let has_ksp = processors
        .iter()
        .any(|p| p.kind == plugins::ProcessorKind::Ksp);

    if has_ksp {
        let ksp_version = plugins::resolve_ksp_version(&ctx.manifest);
        let ksp_toolchain = plugins::ensure_ksp_toolchain(cache, &ksp_version).await?;

        if let Some(ref ksp) = ksp_toolchain {
            let ksp_ap = plugins::ApContext {
                processors,
                cache,
                sources: all_kotlin_dirs,
                library_jars: &ctx.classpath.compile_jars,
                processor_scope_jars: &ctx.classpath.ksp_jars,
                all_processor_jars: &ctx.classpath.processor_jars,
                kotlin_home: &ctx.preflight.toolchain.home,
                jdk_home: &ctx.preflight.jdk.home,
                project_dir: &ctx.project_dir,
                generated_dir: &ctx.generated_dir,
            };

            match ksp {
                plugins::KspToolchain::Ksp2 { .. } => {
                    let ran = plugins::run_ksp2_standalone(
                        ksp,
                        &ksp_ap,
                        &ctx.preflight.java_target,
                        &ctx.manifest.package.name,
                        &ctx.manifest.ksp_options,
                        changed_files.as_deref(),
                    )?;
                    let mode = if changed_files.is_some() {
                        "KSP2 annotation processing (incremental)"
                    } else {
                        "KSP2 annotation processing"
                    };
                    if ran && !opts.quiet {
                        status("Running", mode);
                    }
                }
                plugins::KspToolchain::Ksp1 { .. } => {
                    let ksp1_ap = plugins::ApContext {
                        sources: main_sources,
                        ..ksp_ap
                    };
                    run_ksp1_pass(ksp, &ksp1_ap, &ctx.profile, &ctx.manifest.ksp_options)?;
                    if !opts.quiet {
                        status("Running", "KSP1 annotation processing");
                    }
                }
            }
        }
    }

    // KAPT pre-build (no incremental support — always full pass)
    let has_kapt = processors
        .iter()
        .any(|p| p.kind == plugins::ProcessorKind::Kapt);

    if has_kapt {
        let kapt_ap = plugins::ApContext {
            processors,
            cache,
            sources: main_sources,
            library_jars: &ctx.classpath.compile_jars,
            processor_scope_jars: &ctx.classpath.kapt_jars,
            all_processor_jars: &ctx.classpath.processor_jars,
            kotlin_home: &ctx.preflight.toolchain.home,
            jdk_home: &ctx.preflight.jdk.home,
            project_dir: &ctx.project_dir,
            generated_dir: &ctx.generated_dir,
        };
        let generated = plugins::run_kapt_pass(
            &kapt_ap,
            &ctx.profile,
            &ctx.manifest.kapt_options,
            &ctx.preflight.java_target,
        )?;
        if generated && !opts.quiet {
            status("Running", "KAPT annotation processing");
        }
    }

    mark_annotation_processing_done(
        main_sources,
        processors,
        cache,
        &ctx.project_dir,
        &ap_fp_dir,
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Phase 2: Main compilation
// ---------------------------------------------------------------------------

fn run_main_compilation(
    ctx: &crate::BuildContext,
    processors: &[plugins::ProcessorInfo],
    main_sources: &[PathBuf],
    cache: &kargo_maven::cache::LocalCache,
    opts: &BuildOptions,
) -> miette::Result<CompilationOutput> {
    let mut compile_classpath = ctx.classpath.compile_jars.clone();

    let kotlin_lib = ctx.preflight.toolchain.home.join("lib");
    for jar_name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS {
        let jar = kotlin_lib.join(jar_name);
        if jar.is_file()
            && !compile_classpath
                .iter()
                .any(|p| p.file_name() == jar.file_name())
        {
            compile_classpath.push(jar);
        }
    }

    let mut compiler_args = ctx.profile.compiler_args.clone();
    detect_compiler_plugins(
        &ctx.lockfile,
        &ctx.preflight.toolchain.home,
        &mut compiler_args,
    );

    let kapt_sources_dir = plugins::KaptPaths::new(&ctx.generated_dir).sources;
    let has_kapt_java = kapt_sources_dir.is_dir() && plugins::walkdir_has_java(&kapt_sources_dir);

    let processor_jar_paths: Vec<PathBuf> = processors
        .iter()
        .filter_map(|p| cache.get_jar(&p.group, &p.artifact, &p.version, None))
        .collect();

    let (gen_dirs, gen_files) = collect_generated_sources(&ctx.generated_dir);
    let mut all_main_sources = main_sources.to_vec();
    all_main_sources.extend(gen_files);

    let main_unit = CompilationUnit {
        name: "main".into(),
        target: ctx.target,
        sources: all_main_sources,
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
        generated_sources: gen_dirs,
        processor_jars: processor_jar_paths,
    };

    let mut graph = UnitGraph::new();
    graph.add_unit(main_unit.clone());

    let kotlin_ver = ctx.preflight.toolchain.version.to_string();
    let fp_dir =
        fingerprint::storage_dir(&ctx.project_dir, ctx.target.kebab_name(), &ctx.profile_name);
    let decision = incremental::check(&main_unit, &fp_dir, &kotlin_ver);
    let mut compiled = false;

    match decision {
        IncrementalDecision::UpToDate => {
            ui::detail("main: up-to-date (skipped)");
        }
        IncrementalDecision::NeedsRebuild(fp) => {
            let build_cache = BuildCache::new(BuildCache::default_path(), None);
            if build_cache.restore(&fp, &ctx.classes_dir)? {
                ui::detail("main: restored from cache");
                incremental::mark_complete(&fp_dir, "main", &fp, &main_unit, &kotlin_ver)?;
                compiled = true;
            } else {
                let compiler = CompilerDispatch::resolve(
                    ctx.target,
                    ctx.preflight.toolchain.clone(),
                    ctx.preflight.jdk.home.clone(),
                    ctx.preflight.java_target.clone(),
                );

                let output = compiler.compile(&main_unit, &ctx.env)?;

                if !output.success {
                    print_diagnostics(&output.diagnostics);
                    return Err(KargoError::Compilation {
                        message: "see the diagnostics above".into(),
                    }
                    .into());
                }

                if !output.diagnostics.is_empty() && opts.verbose {
                    print_diagnostics(&output.diagnostics);
                }

                if has_kapt_java {
                    compile_kapt_java(
                        processors,
                        &ctx.preflight.jdk.home,
                        &ctx.generated_dir,
                        &kapt_sources_dir,
                        &ctx.classes_dir,
                        &main_unit.classpath,
                        &ctx.preflight.java_target,
                    )?;
                }

                incremental::mark_complete(&fp_dir, "main", &fp, &main_unit, &kotlin_ver)?;
                let _ = build_cache.put(&fp, &ctx.classes_dir);
                compiled = true;
            }
        }
    }

    Ok(CompilationOutput {
        compiled,
        main_unit,
    })
}

// ---------------------------------------------------------------------------
// Phase 3: Package output
// ---------------------------------------------------------------------------

fn package_output(ctx: &crate::BuildContext, compiled: bool) -> miette::Result<Option<PathBuf>> {
    // Copy resources
    let resource_dirs: Vec<PathBuf> = ctx
        .discovered
        .main_sources
        .iter()
        .flat_map(|ss| ss.resource_dirs.clone())
        .collect();
    copy_resources(&resource_dirs, &ctx.resources_dir);

    if compiled {
        let output_dir = ctx.build_dir.join("output");
        std::fs::create_dir_all(&output_dir).map_err(KargoError::Io)?;
        let jar_name = format!(
            "{}-{}.jar",
            ctx.manifest.package.name, ctx.manifest.package.version
        );
        let jar_path = output_dir.join(&jar_name);
        package_jar(
            &ctx.preflight.jdk.home,
            &ctx.classes_dir,
            &ctx.resources_dir,
            &jar_path,
            ctx.manifest.package.main_class.as_deref(),
        )
    } else {
        let jar_name = format!(
            "{}-{}.jar",
            ctx.manifest.package.name, ctx.manifest.package.version
        );
        let jar_path = ctx.build_dir.join("output").join(&jar_name);
        if jar_path.is_file() {
            Ok(Some(jar_path))
        } else {
            Ok(None)
        }
    }
}

// ---------------------------------------------------------------------------
// BuildConfig generation
// ---------------------------------------------------------------------------

fn generate_build_config(ctx: &crate::BuildContext, profile_name: &str) -> miette::Result<PathBuf> {
    let is_debug = ctx.profile.debug.unwrap_or(profile_name != "release");

    let kotlin_package = ctx.manifest.package.group.clone().or_else(|| {
        ctx.manifest
            .package
            .main_class
            .as_deref()
            .and_then(kargo_compiler::buildconfig::package_from_main_class)
    });

    let mut build_config_fields = ctx.manifest.build_config.clone();
    if let Some(ref flavors) = ctx.manifest.flavors {
        let selected: std::collections::BTreeMap<String, String> =
            flavors.default.clone().unwrap_or_default();

        for (dimension, flavor_name) in &selected {
            if let Some(dim_map) = flavors.dimension_flavors.get(dimension) {
                if let Some(def) = dim_map.get(flavor_name) {
                    for (k, v) in &def.build_config {
                        build_config_fields.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }

    kargo_compiler::buildconfig::generate(
        &ctx.generated_dir,
        kotlin_package.as_deref(),
        &ctx.manifest.package.name,
        &ctx.manifest.package.version,
        profile_name,
        is_debug,
        &build_config_fields,
    )
}

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

fn copy_resources(resource_dirs: &[PathBuf], target: &Path) {
    for dir in resource_dirs {
        if !dir.is_dir() {
            continue;
        }
        copy_dir_contents(dir, target);
    }
}

fn copy_dir_contents(src: &Path, dst: &Path) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let dest = dst.join(entry.file_name());
        if path.is_dir() {
            if let Err(e) = std::fs::create_dir_all(&dest) {
                tracing::warn!("Failed to create directory {}: {e}", dest.display());
            }
            copy_dir_contents(&path, &dest);
        } else if let Err(e) = std::fs::copy(&path, &dest) {
            tracing::warn!(
                "Failed to copy {} to {}: {e}",
                path.display(),
                dest.display()
            );
        }
    }
}

/// Package compiled classes and resources into a JAR using `jar` from the JDK.
fn package_jar(
    jdk_home: &Path,
    classes_dir: &Path,
    resources_dir: &Path,
    jar_path: &Path,
    main_class: Option<&str>,
) -> miette::Result<Option<PathBuf>> {
    let jar_bin = kargo_toolchain::sdk::jdk_tool(jdk_home, "jar");
    if !jar_bin.is_file() {
        return Ok(None);
    }

    let has_classes = classes_dir.is_dir()
        && std::fs::read_dir(classes_dir)
            .map(|rd| rd.flatten().next().is_some())
            .unwrap_or(false);
    if !has_classes {
        return Ok(None);
    }

    let mut args = vec!["cf".to_string(), jar_path.to_string_lossy().to_string()];

    if let Some(mc) = main_class {
        args[0] = "cfe".to_string();
        args.insert(2, mc.to_string());
    }

    args.push("-C".into());
    args.push(classes_dir.to_string_lossy().to_string());
    args.push(".".into());

    if resources_dir.is_dir()
        && std::fs::read_dir(resources_dir)
            .map(|rd| rd.flatten().next().is_some())
            .unwrap_or(false)
    {
        args.push("-C".into());
        args.push(resources_dir.to_string_lossy().to_string());
        args.push(".".into());
    }

    let cmd = kargo_util::process::CommandBuilder::new(jar_bin.to_string_lossy().to_string())
        .args(args)
        .env("JAVA_HOME", jdk_home.to_string_lossy().to_string());

    let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
        program: "jar".to_string(),
        message: e.to_string(),
    })?;

    if output.status.success() {
        Ok(Some(jar_path.to_path_buf()))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        ui::status_warn("Warning", &format!("JAR packaging failed: {stderr}"));
        Ok(None)
    }
}

/// Auto-detect Kotlin compiler plugins needed based on resolved dependencies.
pub fn detect_compiler_plugins(
    lockfile: &Lockfile,
    kotlin_home: &Path,
    compiler_args: &mut Vec<String>,
) {
    let needs_serialization = lockfile.package.iter().any(|pkg| {
        pkg.group.starts_with("org.jetbrains.kotlinx")
            && pkg.name.starts_with("kotlinx-serialization")
    });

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

/// Run KSP1 as a separate `kotlinc` pass with `-Xplugin`.
fn run_ksp1_pass(
    ksp: &plugins::KspToolchain,
    ap: &plugins::ApContext<'_>,
    profile: &kargo_core::profile::Profile,
    ksp_options: &std::collections::BTreeMap<String, String>,
) -> miette::Result<()> {
    let mut args = plugins::build_ksp1_args(
        ap.processors,
        ap.cache,
        ksp,
        ap.processor_scope_jars,
        ap.generated_dir,
        ap.project_dir,
        ksp_options,
    );
    if args.is_empty() {
        return Ok(());
    }

    let ksp_classes = ap.generated_dir.join("ksp").join("ksp1_classes");
    std::fs::create_dir_all(&ksp_classes).map_err(KargoError::Io)?;

    for arg in &profile.compiler_args {
        if arg.contains("Xplugin") {
            args.push(arg.clone());
        }
    }
    let serial_plugin = ap
        .kotlin_home
        .join("lib")
        .join("kotlinx-serialization-compiler-plugin.jar");
    if serial_plugin.is_file() {
        args.push(format!("-Xplugin={}", serial_plugin.to_string_lossy()));
    }

    if !ap.library_jars.is_empty() {
        args.push("-classpath".to_string());
        args.push(crate::classpath_string_with_stdlib(
            ap.library_jars,
            ap.kotlin_home,
        ));
    }

    args.push("-d".to_string());
    args.push(ksp_classes.to_string_lossy().to_string());

    for src in ap.sources {
        if !plugins::references_generated_imports(src) {
            args.push(src.to_string_lossy().to_string());
        }
    }

    let kotlinc = kargo_toolchain::discovery::launcher(ap.kotlin_home, "kotlinc");
    tracing::debug!("ksp1: {} {}", kotlinc.display(), args.join(" "));

    let argfile = ap.generated_dir.join("ksp").join("ksp1-args.txt");
    let argfile_arg = kargo_compiler::argfile::write(&argfile, &args)?;

    let output = kargo_util::process::CommandBuilder::new(kotlinc.to_string_lossy().to_string())
        .arg(argfile_arg)
        .exec()
        .map_err(|e| KargoError::ProcessSpawn {
            program: "KSP1".to_string(),
            message: e.to_string(),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("e: ") && !stderr.contains("unresolved reference") {
            return Err(KargoError::Compilation {
                message: format!("KSP1 annotation processing failed:\n{stderr}"),
            }
            .into());
        }
    }

    if let Err(e) = std::fs::remove_dir_all(&ksp_classes) {
        tracing::warn!(
            "Failed to remove KSP classes directory {}: {e}",
            ksp_classes.display()
        );
    }

    Ok(())
}

/// Compile KAPT-generated Java sources with `javac`.
fn compile_kapt_java(
    processors: &[plugins::ProcessorInfo],
    jdk_home: &Path,
    generated_dir: &Path,
    java_source_dir: &Path,
    classes_dir: &Path,
    classpath: &[PathBuf],
    java_target: &str,
) -> miette::Result<()> {
    let javac = kargo_toolchain::sdk::jdk_tool(jdk_home, "javac");
    if !javac.is_file() {
        return Err(KargoError::MissingTool {
            tool: "javac".to_string(),
            path: javac.display().to_string(),
        }
        .into());
    }

    let mut java_files = Vec::new();
    collect_java_files(java_source_dir, &mut java_files);
    if java_files.is_empty() {
        return Ok(());
    }

    let mut cp_parts: Vec<String> = vec![classes_dir.to_string_lossy().to_string()];
    for jar in classpath {
        cp_parts.push(jar.to_string_lossy().to_string());
    }
    let cp = cp_parts.join(if cfg!(windows) { ";" } else { ":" });

    let mut args = vec![
        "-classpath".to_string(),
        cp,
        "-d".to_string(),
        classes_dir.to_string_lossy().to_string(),
        "-source".to_string(),
        java_target.to_string(),
        "-target".to_string(),
        java_target.to_string(),
    ];
    for f in &java_files {
        args.push(f.to_string_lossy().to_string());
    }

    tracing::debug!("kapt javac: {} {}", javac.display(), args.join(" "));

    // javac reads the same argfile format as kotlinc, and a processor that
    // generates a file per declaration gets a long command line the same way.
    let argfile = generated_dir.join("kapt").join("javac-args.txt");
    let argfile_arg = kargo_compiler::argfile::write(&argfile, &args)?;

    let output = kargo_util::process::CommandBuilder::new(javac.to_string_lossy().to_string())
        .arg(argfile_arg)
        .exec()
        .map_err(|e| KargoError::ProcessSpawn {
            program: "javac".to_string(),
            message: e.to_string(),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        ui::relay_stderr(&stderr);
        // The sources are a processor's output, not anything the user wrote, so
        // the processor is what a reader needs named here.
        return Err(KargoError::AnnotationProcessing {
            processor: plugins::kapt_processor_label(processors),
            message: "the generated Java sources do not compile".into(),
        }
        .into());
    }

    Ok(())
}

fn collect_java_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_java_files(&p, out);
        } else if p.extension().is_some_and(|ext| ext == "java") {
            out.push(p);
        }
    }
}

fn print_diagnostics(diagnostics: &[kargo_compiler::unit::Diagnostic]) {
    use kargo_compiler::unit::DiagnosticSeverity;
    for d in diagnostics {
        let prefix = match d.severity {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warning",
            DiagnosticSeverity::Info => "info",
        };
        let location = match (&d.file, d.line) {
            (Some(f), Some(l)) => format!("{f}:{l}: "),
            (Some(f), None) => format!("{f}: "),
            _ => String::new(),
        };
        ui::diagnostic(&format!("{location}{prefix}: {}", d.message));
    }
}

/// Collect generated source directories and individual files for compilation.
/// Returns `(directories, individual_files)`.
///
/// Only includes specific known output directories (ksp/kotlin, ksp/java,
/// kapt/sources) to avoid recursing into KSP2 internal directories
/// (caches, backups) that would cause duplicate declarations.
fn collect_generated_sources(generated_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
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
            if path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext == "kt" || ext == "java")
            {
                files.push(path);
            }
        }
    }

    if dirs.is_empty() && files.is_empty() {
        dirs.push(generated_dir.to_path_buf());
    }

    (dirs, files)
}

// ---------------------------------------------------------------------------
// Annotation processing: two-tier skip logic (mtime + content fingerprint)
// ---------------------------------------------------------------------------

fn ap_inputs_max_mtime(
    sources: &[PathBuf],
    processors: &[plugins::ProcessorInfo],
    cache: &kargo_maven::cache::LocalCache,
    project_dir: &Path,
) -> u64 {
    use std::time::SystemTime;

    let mut max = 0u64;
    let mtime_of = |p: &Path| -> u64 {
        p.metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    };

    for src in sources {
        max = max.max(mtime_of(src));
    }
    for p in processors {
        if let Some(jar) = cache.get_jar(&p.group, &p.artifact, &p.version, None) {
            max = max.max(mtime_of(&jar));
        }
    }
    max = max.max(mtime_of(&project_dir.join("Kargo.toml")));
    max
}

/// Per-file content hashes for AP inputs plus a composite fingerprint.
struct ApFingerprint {
    composite: String,
    file_hashes: HashMap<String, String>,
}

/// Content-based fingerprint of all AP inputs: source file contents,
/// processor JAR filenames, and Kargo.toml contents.
fn ap_inputs_fingerprint(
    sources: &[PathBuf],
    processors: &[plugins::ProcessorInfo],
    cache: &kargo_maven::cache::LocalCache,
    project_dir: &Path,
) -> ApFingerprint {
    use kargo_util::hash::sha256_bytes;

    let mut parts: Vec<String> = Vec::new();
    let mut file_hashes: HashMap<String, String> = HashMap::new();

    let mut sorted_sources: Vec<&PathBuf> = sources.iter().collect();
    sorted_sources.sort();
    for src in sorted_sources {
        if let Ok(content) = std::fs::read(src) {
            let h = sha256_bytes(&content);
            let key = src.to_string_lossy().to_string();
            parts.push(format!("src:{key}:{h}"));
            file_hashes.insert(key, h);
        }
    }

    let mut proc_entries: Vec<String> = processors
        .iter()
        .filter_map(|p| {
            cache
                .get_jar(&p.group, &p.artifact, &p.version, None)
                .and_then(|jar| jar.file_name().map(|f| f.to_string_lossy().to_string()))
        })
        .collect();
    proc_entries.sort();
    for jar in &proc_entries {
        parts.push(format!("proc:{jar}"));
    }

    let manifest_path = project_dir.join("Kargo.toml");
    if let Ok(content) = std::fs::read(&manifest_path) {
        let h = sha256_bytes(&content);
        parts.push(format!("manifest:{h}"));
    }

    let combined = parts.join("\n");
    ApFingerprint {
        composite: sha256_bytes(combined.as_bytes()),
        file_hashes,
    }
}

fn load_ap_file_hashes(fp_dir: &Path) -> HashMap<String, String> {
    let path = fp_dir.join("ap.file_hashes");
    let Ok(content) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    content
        .lines()
        .filter_map(|line| {
            let (path_str, hash) = line.split_once('\t')?;
            Some((path_str.to_string(), hash.to_string()))
        })
        .collect()
}

fn save_ap_file_hashes(fp_dir: &Path, hashes: &HashMap<String, String>) {
    let path = fp_dir.join("ap.file_hashes");
    let mut entries: Vec<(&str, &str)> = hashes
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    entries.sort_by_key(|(k, _)| *k);
    let content: String = entries
        .iter()
        .map(|(k, v)| format!("{k}\t{v}"))
        .collect::<Vec<_>>()
        .join("\n");
    if let Err(e) = std::fs::write(&path, &content) {
        tracing::warn!("Failed to write AP file hashes {}: {e}", path.display());
    }
}

/// Compute which source files changed compared to the stored per-file hashes.
/// Returns `None` if there are no stored hashes (first build / clean).
fn compute_changed_sources(
    sources: &[PathBuf],
    current_hashes: &HashMap<String, String>,
    fp_dir: &Path,
) -> Option<Vec<PathBuf>> {
    let stored = load_ap_file_hashes(fp_dir);
    if stored.is_empty() {
        return None;
    }

    let mut changed = Vec::new();
    for src in sources {
        let key = src.to_string_lossy().to_string();
        let current = current_hashes.get(&key);
        let previous = stored.get(&key);
        match (current, previous) {
            (Some(c), Some(p)) if c == p => {} // unchanged
            _ => changed.push(src.clone()),    // new, removed, or changed
        }
    }

    // Also detect removed files (in stored but not in current)
    for stored_key in stored.keys() {
        if !current_hashes.contains_key(stored_key) {
            changed.push(PathBuf::from(stored_key));
        }
    }

    Some(changed)
}

/// Result of the AP skip check: either skip entirely, run a full pass, or
/// run an incremental pass with a list of changed source files.
enum ApDecision {
    UpToDate,
    FullRun,
    Incremental(Vec<PathBuf>),
}

fn annotation_processing_decision(
    sources: &[PathBuf],
    processors: &[plugins::ProcessorInfo],
    cache: &kargo_maven::cache::LocalCache,
    project_dir: &Path,
    generated_dir: &Path,
    fp_dir: &Path,
) -> ApDecision {
    let has_kapt = processors
        .iter()
        .any(|p| p.kind == plugins::ProcessorKind::Kapt);
    let has_ksp = processors
        .iter()
        .any(|p| p.kind == plugins::ProcessorKind::Ksp);

    let kapt_output = generated_dir.join("kapt").join("sources");
    let ksp_output = generated_dir.join("ksp").join("kotlin");

    let ap_output_exists = (has_kapt && kapt_output.is_dir() && !dir_is_empty(&kapt_output))
        || (has_ksp && ksp_output.is_dir() && !dir_is_empty(&ksp_output));

    if !ap_output_exists {
        return ApDecision::FullRun;
    }

    // Fast path: mtime comparison + source count check.
    // File removal doesn't increase max mtime, so we also compare the number
    // of source files against the stored per-file hash count.
    let mtime_marker = fp_dir.join("ap.mtime");
    let stored_mtime: u64 = std::fs::read_to_string(&mtime_marker)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if stored_mtime == 0 {
        return ApDecision::FullRun;
    }

    let stored_file_count = load_ap_file_hashes(fp_dir).len();
    let current_mtime = ap_inputs_max_mtime(sources, processors, cache, project_dir);
    if current_mtime <= stored_mtime && sources.len() == stored_file_count {
        return ApDecision::UpToDate;
    }

    // Slow path: mtime changed, but check if content actually changed.
    let fp_marker = fp_dir.join("ap.fingerprint");
    let stored_fp = std::fs::read_to_string(&fp_marker)
        .ok()
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    if stored_fp.is_empty() {
        return ApDecision::FullRun;
    }

    let current = ap_inputs_fingerprint(sources, processors, cache, project_dir);
    if current.composite == stored_fp {
        let _ = std::fs::write(&mtime_marker, current_mtime.to_string());
        return ApDecision::UpToDate;
    }

    // Content changed — compute which specific files changed for KSP2 incremental
    match compute_changed_sources(sources, &current.file_hashes, fp_dir) {
        Some(changed) if !changed.is_empty() => ApDecision::Incremental(changed),
        Some(_) => ApDecision::FullRun, // hashes exist but diff is empty (shouldn't happen)
        None => ApDecision::FullRun,    // no stored hashes — first build
    }
}

fn mark_annotation_processing_done(
    sources: &[PathBuf],
    processors: &[plugins::ProcessorInfo],
    cache: &kargo_maven::cache::LocalCache,
    project_dir: &Path,
    fp_dir: &Path,
) {
    if let Err(e) = std::fs::create_dir_all(fp_dir) {
        tracing::warn!(
            "Failed to create fingerprint directory {}: {e}",
            fp_dir.display()
        );
        return;
    }

    let current_mtime = ap_inputs_max_mtime(sources, processors, cache, project_dir);
    let mtime_marker = fp_dir.join("ap.mtime");
    if let Err(e) = std::fs::write(&mtime_marker, current_mtime.to_string()) {
        tracing::warn!(
            "Failed to write AP mtime marker {}: {e}",
            mtime_marker.display()
        );
    }

    let current = ap_inputs_fingerprint(sources, processors, cache, project_dir);
    let fp_marker = fp_dir.join("ap.fingerprint");
    if let Err(e) = std::fs::write(&fp_marker, &current.composite) {
        tracing::warn!(
            "Failed to write AP fingerprint {}: {e}",
            fp_marker.display()
        );
    }

    save_ap_file_hashes(fp_dir, &current.file_hashes);
}

fn dir_is_empty(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            return false;
        }
        if path.is_dir() && !dir_is_empty(&path) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use kargo_maven::cache::LocalCache;

    /// Write `content` to `path`, creating the parent directories.
    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    fn ksp_processor() -> plugins::ProcessorInfo {
        plugins::ProcessorInfo {
            name: "codegen".into(),
            group: "com.example".into(),
            artifact: "codegen-ksp".into(),
            version: "1.0.0".into(),
            kind: plugins::ProcessorKind::Ksp,
        }
    }

    fn kapt_processor() -> plugins::ProcessorInfo {
        plugins::ProcessorInfo {
            name: "dagger".into(),
            group: "com.google.dagger".into(),
            artifact: "dagger-compiler".into(),
            version: "2.51".into(),
            kind: plugins::ProcessorKind::Kapt,
        }
    }

    /// Place a processor JAR where `LocalCache` looks for it, so the cache
    /// lookups inside the fingerprint helpers resolve to a real file.
    fn cache_processor_jar(project_dir: &Path, p: &plugins::ProcessorInfo) -> PathBuf {
        let jar = project_dir
            .join(".kargo")
            .join("dependencies")
            .join(p.group.replace('.', "/"))
            .join(&p.artifact)
            .join(&p.version)
            .join(format!("{}-{}.jar", p.artifact, p.version));
        write(&jar, "not really a jar");
        jar
    }

    // -- copy_resources / copy_dir_contents -------------------------------

    #[test]
    fn copy_resources_mirrors_nested_directories() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("res");
        write(&src.join("top.txt"), "top");
        write(&src.join("nested").join("deep").join("inner.txt"), "inner");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_resources(&[src], &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("top.txt")).ok(),
            Some("top".to_string()),
            "a top-level resource has to land directly in the target"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("nested").join("deep").join("inner.txt")).ok(),
            Some("inner".to_string()),
            "the directory layout under a resource root has to be preserved"
        );
    }

    #[test]
    fn copy_resources_merges_several_roots_and_skips_missing_ones() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let first = tmp.path().join("a");
        let second = tmp.path().join("b");
        write(&first.join("one.txt"), "one");
        write(&second.join("two.txt"), "two");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        // A root that does not exist is a normal case: a source set may declare
        // a resource directory the project never created.
        copy_resources(&[first, tmp.path().join("absent"), second], &dst);

        assert!(dst.join("one.txt").is_file(), "the first root was copied");
        assert!(dst.join("two.txt").is_file(), "the second root was copied");
    }

    // -- collect_java_files ------------------------------------------------

    #[test]
    fn collect_java_files_recurses_and_ignores_other_extensions() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path();
        write(&root.join("A.java"), "");
        write(&root.join("pkg").join("B.java"), "");
        write(&root.join("pkg").join("C.kt"), "");
        write(&root.join("notes.txt"), "");

        let mut found = Vec::new();
        collect_java_files(root, &mut found);
        let mut names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap_or_default().to_string_lossy().into())
            .collect();
        names.sort();

        assert_eq!(
            names,
            vec!["A.java".to_string(), "B.java".to_string()],
            "only .java files, at any depth, are javac inputs"
        );
    }

    #[test]
    fn collect_java_files_on_a_missing_directory_yields_nothing() {
        let mut found = Vec::new();
        collect_java_files(Path::new("no-such-directory-for-ops-build"), &mut found);
        assert!(found.is_empty(), "an unreadable directory is not an error");
    }

    // -- collect_generated_sources ----------------------------------------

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

    // -- dir_is_empty ------------------------------------------------------

    #[test]
    fn dir_is_empty_sees_through_empty_subdirectories() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path().join("root");
        std::fs::create_dir_all(root.join("a").join("b")).expect("the temp dir is writable");

        assert!(
            dir_is_empty(&root),
            "a tree of empty directories holds no generated sources"
        );

        write(&root.join("a").join("b").join("Gen.kt"), "");
        assert!(
            !dir_is_empty(&root),
            "one file at any depth makes the tree non-empty"
        );
    }

    #[test]
    fn dir_is_empty_treats_an_unreadable_path_as_empty() {
        assert!(
            dir_is_empty(Path::new("no-such-directory-for-ops-build")),
            "a missing AP output directory means there is nothing to reuse"
        );
    }

    // -- AP file hashes ----------------------------------------------------

    #[test]
    fn ap_file_hashes_round_trip_through_the_marker_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let fp_dir = tmp.path();
        let mut hashes = HashMap::new();
        hashes.insert("b.kt".to_string(), "hash-b".to_string());
        hashes.insert("a.kt".to_string(), "hash-a".to_string());

        save_ap_file_hashes(fp_dir, &hashes);
        assert_eq!(
            load_ap_file_hashes(fp_dir),
            hashes,
            "what was saved has to read back identically"
        );

        let raw = std::fs::read_to_string(fp_dir.join("ap.file_hashes"))
            .expect("save_ap_file_hashes wrote the marker");
        assert_eq!(
            raw.lines().next(),
            Some("a.kt\thash-a"),
            "entries are written in sorted order so the marker is reproducible"
        );
    }

    #[test]
    fn load_ap_file_hashes_ignores_lines_without_a_separator() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(
            &tmp.path().join("ap.file_hashes"),
            "good.kt\thash\ntruncated-line\n",
        );

        let loaded = load_ap_file_hashes(tmp.path());

        assert_eq!(loaded.len(), 1, "the malformed line is dropped, not fatal");
        assert_eq!(loaded.get("good.kt").map(String::as_str), Some("hash"));
    }

    #[test]
    fn load_ap_file_hashes_without_a_marker_is_empty() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        assert!(
            load_ap_file_hashes(tmp.path()).is_empty(),
            "a clean build has no stored hashes"
        );
    }

    // -- compute_changed_sources -------------------------------------------

    #[test]
    fn compute_changed_sources_is_none_on_a_first_build() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut current = HashMap::new();
        current.insert("a.kt".to_string(), "hash-a".to_string());

        assert!(
            compute_changed_sources(&[PathBuf::from("a.kt")], &current, tmp.path()).is_none(),
            "with no stored hashes there is no diff to compute, only a full run"
        );
    }

    #[test]
    fn compute_changed_sources_reports_changed_added_and_removed_files() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let fp_dir = tmp.path();
        let mut stored = HashMap::new();
        stored.insert("same.kt".to_string(), "hash-1".to_string());
        stored.insert("edited.kt".to_string(), "hash-2".to_string());
        stored.insert("deleted.kt".to_string(), "hash-3".to_string());
        save_ap_file_hashes(fp_dir, &stored);

        let mut current = HashMap::new();
        current.insert("same.kt".to_string(), "hash-1".to_string());
        current.insert("edited.kt".to_string(), "hash-2-changed".to_string());
        current.insert("added.kt".to_string(), "hash-4".to_string());
        let sources = vec![
            PathBuf::from("same.kt"),
            PathBuf::from("edited.kt"),
            PathBuf::from("added.kt"),
        ];

        let changed = compute_changed_sources(&sources, &current, fp_dir)
            .expect("stored hashes exist, so a diff is available");
        let mut names: Vec<String> = changed.iter().map(|p| p.to_string_lossy().into()).collect();
        names.sort();

        assert_eq!(
            names,
            vec![
                "added.kt".to_string(),
                "deleted.kt".to_string(),
                "edited.kt".to_string()
            ],
            "a removed file has to reach the processor too, or its output is never withdrawn"
        );
    }

    // -- fingerprints ------------------------------------------------------

    #[test]
    fn ap_inputs_fingerprint_is_stable_and_tracks_source_content() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let src = project.join("src").join("Main.kt");
        write(&src, "fun main() {}");
        let cache = LocalCache::new(project);
        let sources = vec![src.clone()];

        let first = ap_inputs_fingerprint(&sources, &[], &cache, project);
        let again = ap_inputs_fingerprint(&sources, &[], &cache, project);
        assert_eq!(
            first.composite, again.composite,
            "the same inputs have to hash the same, or every build reruns AP"
        );
        assert_eq!(
            first.file_hashes.len(),
            1,
            "each readable source contributes one per-file hash"
        );

        write(&src, "fun main() { println(1) }");
        let edited = ap_inputs_fingerprint(&sources, &[], &cache, project);
        assert_ne!(
            first.composite, edited.composite,
            "editing a source has to change the composite fingerprint"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_changes_when_the_manifest_changes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let manifest = project.join("Kargo.toml");
        write(&manifest, "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);

        let before = ap_inputs_fingerprint(&[], &[], &cache, project).composite;
        write(&manifest, "[package]\nname = \"x\"\nversion = \"0.2.0\"\n");
        let after = ap_inputs_fingerprint(&[], &[], &cache, project).composite;

        assert_ne!(
            before, after,
            "a processor option can live in Kargo.toml, so the manifest is an AP input"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_skips_unreadable_sources() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let cache = LocalCache::new(project);

        let fp = ap_inputs_fingerprint(&[project.join("gone.kt")], &[], &cache, project);

        assert!(
            fp.file_hashes.is_empty(),
            "a source that cannot be read contributes no hash rather than failing the build"
        );
    }

    #[test]
    fn ap_inputs_fingerprint_includes_cached_processor_jars() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);
        let processor = ksp_processor();

        let without_jar =
            ap_inputs_fingerprint(&[], std::slice::from_ref(&processor), &cache, project);
        cache_processor_jar(project, &processor);
        let with_jar = ap_inputs_fingerprint(&[], &[processor], &cache, project);

        assert_ne!(
            without_jar.composite, with_jar.composite,
            "a processor whose JAR is now cached is a different input set"
        );
    }

    #[test]
    fn ap_inputs_max_mtime_covers_sources_jars_and_the_manifest() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
        let cache = LocalCache::new(project);

        let manifest_only = ap_inputs_max_mtime(&[], &[], &cache, project);
        assert!(
            manifest_only > 0,
            "Kargo.toml alone gives a non-zero high-water mark"
        );

        let processor = ksp_processor();
        cache_processor_jar(project, &processor);
        let src = project.join("src").join("Main.kt");
        write(&src, "fun main() {}");
        let with_inputs = ap_inputs_max_mtime(&[src], &[processor], &cache, project);
        assert!(
            with_inputs >= manifest_only,
            "the mark is a maximum, so adding newer inputs cannot lower it"
        );
    }

    #[test]
    fn ap_inputs_max_mtime_ignores_inputs_it_cannot_stat() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let cache = LocalCache::new(project);

        // No Kargo.toml, no sources, no cached JARs: nothing is stattable.
        assert_eq!(
            ap_inputs_max_mtime(
                &[project.join("gone.kt")],
                &[ksp_processor()],
                &cache,
                project
            ),
            0,
            "an input with no metadata contributes 0 rather than panicking"
        );
    }

    // -- annotation_processing_decision ------------------------------------

    /// A project with one source, one cached KSP processor, and KSP output
    /// already on disk — the shape every decision test starts from.
    struct ApProject {
        _tmp: tempfile::TempDir,
        project: PathBuf,
        generated: PathBuf,
        fp_dir: PathBuf,
        source: PathBuf,
        processors: Vec<plugins::ProcessorInfo>,
    }

    impl ApProject {
        fn new(kind: plugins::ProcessorKind) -> Self {
            let tmp = tempfile::tempdir().expect("a temp dir is available");
            let project = tmp.path().to_path_buf();
            write(&project.join("Kargo.toml"), "[package]\nname = \"x\"\n");
            let source = project.join("src").join("Main.kt");
            write(&source, "fun main() {}");

            let processor = match kind {
                plugins::ProcessorKind::Ksp => ksp_processor(),
                plugins::ProcessorKind::Kapt => kapt_processor(),
            };
            cache_processor_jar(&project, &processor);

            let generated = project.join("generated");
            let output = match kind {
                plugins::ProcessorKind::Ksp => generated.join("ksp").join("kotlin"),
                plugins::ProcessorKind::Kapt => generated.join("kapt").join("sources"),
            };
            write(&output.join("Gen.kt"), "// generated");

            let fp_dir = project.join(".kargo").join("fingerprints");
            Self {
                _tmp: tmp,
                project,
                generated,
                fp_dir,
                source,
                processors: vec![processor],
            }
        }

        fn cache(&self) -> LocalCache {
            LocalCache::new(&self.project)
        }

        fn decide(&self) -> ApDecision {
            annotation_processing_decision(
                std::slice::from_ref(&self.source),
                &self.processors,
                &self.cache(),
                &self.project,
                &self.generated,
                &self.fp_dir,
            )
        }

        fn mark_done(&self) {
            mark_annotation_processing_done(
                std::slice::from_ref(&self.source),
                &self.processors,
                &self.cache(),
                &self.project,
                &self.fp_dir,
            );
        }
    }

    #[test]
    fn ap_decision_is_a_full_run_when_no_output_exists() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        std::fs::remove_dir_all(p.generated.join("ksp").join("kotlin"))
            .expect("the output dir was created by the fixture");
        p.mark_done();

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "with no generated output there is nothing to reuse, markers or not"
        );
    }

    #[test]
    fn ap_decision_is_a_full_run_when_output_exists_but_markers_do_not() {
        let p = ApProject::new(plugins::ProcessorKind::Kapt);

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "output with no stored mtime cannot be shown to be current"
        );
    }

    #[test]
    fn ap_decision_is_up_to_date_right_after_being_marked_done() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();

        assert!(
            matches!(p.decide(), ApDecision::UpToDate),
            "unchanged inputs plus a stored marker is the skip case"
        );
    }

    #[test]
    fn ap_decision_is_up_to_date_when_an_mtime_moved_but_content_did_not() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        // Rewind the stored mtime so the fast path fails and the content
        // fingerprint is what decides.
        write(&p.fp_dir.join("ap.mtime"), "1");

        assert!(
            matches!(p.decide(), ApDecision::UpToDate),
            "a touched file with identical content must not rerun the processor"
        );
        assert_ne!(
            std::fs::read_to_string(p.fp_dir.join("ap.mtime")).ok(),
            Some("1".to_string()),
            "the fast path is re-primed so the next build skips the hashing"
        );
    }

    #[test]
    fn ap_decision_is_incremental_when_a_source_changed() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        write(&p.source, "fun main() { println(1) }");
        write(&p.fp_dir.join("ap.mtime"), "1");

        match p.decide() {
            ApDecision::Incremental(changed) => assert_eq!(
                changed,
                vec![p.source.clone()],
                "only the edited source is handed to the processor"
            ),
            other => panic!(
                "an edited source is an incremental run, got {}",
                match other {
                    ApDecision::UpToDate => "UpToDate",
                    ApDecision::FullRun => "FullRun",
                    ApDecision::Incremental(_) => unreachable!(),
                }
            ),
        }
    }

    #[test]
    fn ap_decision_is_a_full_run_when_the_content_fingerprint_is_missing() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        write(&p.fp_dir.join("ap.mtime"), "1");
        write(&p.fp_dir.join("ap.fingerprint"), "");

        assert!(
            matches!(p.decide(), ApDecision::FullRun),
            "without a stored fingerprint the slow path cannot prove anything"
        );
    }

    #[test]
    fn ap_decision_is_a_full_run_when_a_source_was_added() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();
        let extra = p.project.join("src").join("Extra.kt");
        write(&extra, "class Extra");

        // The source count no longer matches the stored hash count, so the
        // mtime fast path cannot report UpToDate.
        let decision = annotation_processing_decision(
            &[p.source.clone(), extra],
            &p.processors,
            &p.cache(),
            &p.project,
            &p.generated,
            &p.fp_dir,
        );

        assert!(
            matches!(decision, ApDecision::Incremental(_)),
            "a new source reaches the processor rather than being skipped"
        );
    }

    #[test]
    fn mark_annotation_processing_done_writes_all_three_markers() {
        let p = ApProject::new(plugins::ProcessorKind::Ksp);
        p.mark_done();

        for marker in ["ap.mtime", "ap.fingerprint", "ap.file_hashes"] {
            assert!(
                p.fp_dir.join(marker).is_file(),
                "{marker} has to exist, or the next build cannot skip"
            );
        }
    }

    // -- detect_compiler_plugins -------------------------------------------

    fn locked(group: &str, name: &str) -> kargo_core::lockfile::LockedPackage {
        kargo_core::lockfile::LockedPackage {
            name: name.into(),
            group: group.into(),
            version: "1.0.0".into(),
            checksum: None,
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }
    }

    #[test]
    fn detect_compiler_plugins_adds_serialization_once() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let kotlin_home = tmp.path();
        let plugin_jar = kotlin_home
            .join("lib")
            .join("kotlinx-serialization-compiler-plugin.jar");
        write(&plugin_jar, "jar");

        let lockfile = Lockfile {
            package: vec![locked(
                "org.jetbrains.kotlinx",
                "kotlinx-serialization-json",
            )],
        };
        let mut args = Vec::new();
        detect_compiler_plugins(&lockfile, kotlin_home, &mut args);
        detect_compiler_plugins(&lockfile, kotlin_home, &mut args);

        assert_eq!(
            args,
            vec![format!("-Xplugin={}", plugin_jar.to_string_lossy())],
            "the plugin is added once; a duplicate -Xplugin is a compiler error"
        );
    }

    #[test]
    fn detect_compiler_plugins_is_quiet_without_a_serialization_dependency() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(
            &tmp.path()
                .join("lib")
                .join("kotlinx-serialization-compiler-plugin.jar"),
            "jar",
        );
        let lockfile = Lockfile {
            package: vec![locked("org.jetbrains.kotlinx", "kotlinx-coroutines-core")],
        };

        let mut args = Vec::new();
        detect_compiler_plugins(&lockfile, tmp.path(), &mut args);

        assert!(
            args.is_empty(),
            "the plugin is only enabled for projects that use serialization"
        );
    }

    #[test]
    fn detect_compiler_plugins_is_quiet_when_the_plugin_jar_is_absent() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let lockfile = Lockfile {
            package: vec![locked(
                "org.jetbrains.kotlinx",
                "kotlinx-serialization-core",
            )],
        };

        let mut args = Vec::new();
        detect_compiler_plugins(&lockfile, tmp.path(), &mut args);

        assert!(
            args.is_empty(),
            "an older Kotlin distribution ships no plugin jar, which is not an error"
        );
    }

    // -- package_jar -------------------------------------------------------

    #[test]
    fn package_jar_declines_when_the_jdk_has_no_jar_tool() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let classes = tmp.path().join("classes");
        write(&classes.join("Main.class"), "");

        let packaged = package_jar(
            &tmp.path().join("fake-jdk"),
            &classes,
            &tmp.path().join("resources"),
            &tmp.path().join("out.jar"),
            None,
        )
        .expect("a missing jar tool is reported as `no jar`, not an error");

        assert!(
            packaged.is_none(),
            "without the JDK's jar tool there is nothing to package with"
        );
    }

    #[test]
    fn package_jar_declines_when_there_are_no_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let classes = tmp.path().join("classes");
        std::fs::create_dir_all(&classes).expect("the temp dir is writable");

        let packaged = package_jar(
            &tmp.path().join("fake-jdk"),
            &classes,
            &tmp.path().join("resources"),
            &tmp.path().join("out.jar"),
            Some("com.example.MainKt"),
        )
        .expect("an empty classes dir is reported as `no jar`, not an error");

        assert!(
            packaged.is_none(),
            "an empty classes directory produces no artifact"
        );
    }

    // -- print_diagnostics -------------------------------------------------

    #[test]
    fn print_diagnostics_accepts_every_severity_and_location_shape() {
        use kargo_compiler::unit::{Diagnostic, DiagnosticSeverity};

        // `ui::diagnostic` writes to stderr, so this asserts only that each
        // shape is formatted without panicking.
        print_diagnostics(&[
            Diagnostic {
                severity: DiagnosticSeverity::Error,
                message: "unresolved reference".into(),
                file: Some("Main.kt".into()),
                line: Some(7),
            },
            Diagnostic {
                severity: DiagnosticSeverity::Warning,
                message: "unused variable".into(),
                file: Some("Main.kt".into()),
                line: None,
            },
            Diagnostic {
                severity: DiagnosticSeverity::Info,
                message: "note".into(),
                file: None,
                line: None,
            },
        ]);
    }

    // -- copy_dir_contents -------------------------------------------------

    #[test]
    fn copying_a_directory_brings_its_nested_files() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        write(&src.join("top.txt"), "top");
        write(&src.join("nested").join("deep").join("inner.txt"), "inner");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&src, &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("top.txt")).ok().as_deref(),
            Some("top")
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("nested").join("deep").join("inner.txt"))
                .ok()
                .as_deref(),
            Some("inner"),
            "resources are packaged with their directory structure, which is \
             how they are looked up on the classpath"
        );
    }

    #[test]
    fn copying_overwrites_a_file_already_at_the_destination() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        write(&src.join("config.properties"), "new");
        write(&dst.join("config.properties"), "stale");

        copy_dir_contents(&src, &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("config.properties"))
                .ok()
                .as_deref(),
            Some("new"),
            "a stale copy from an earlier build must not win"
        );
    }

    #[test]
    fn copying_a_directory_that_does_not_exist_is_a_no_op() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&tmp.path().join("absent"), &dst);

        assert!(
            std::fs::read_dir(&dst)
                .expect("the destination still exists")
                .next()
                .is_none(),
            "a project with no resources directory is the common case, not an error"
        );
    }

    #[test]
    fn copying_an_empty_directory_creates_nothing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&src).expect("the temp dir is writable");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&src, &dst);

        assert!(std::fs::read_dir(&dst)
            .expect("the destination still exists")
            .next()
            .is_none());
    }
}
