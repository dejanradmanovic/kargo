//! Operation: build and run tests.
//!
//! Compiles main sources, then compiles test sources against main + test
//! dependencies, and runs the tests using JUnit console launcher or
//! kotlin-test runner.

use std::path::{Path, PathBuf};

use kargo_compiler::build_cache::BuildCache;
use kargo_compiler::classpath;
use kargo_compiler::dispatch::CompilerDispatch;
use kargo_compiler::env::BuildEnv;
use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, IncrementalDecision};
use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_compiler::unit::CompilationUnit;
use kargo_maven::cache::LocalCache;
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::ops_build::{self, BuildOptions};

pub const JUNIT_PLATFORM_GROUP: &str = "org.junit.platform";
pub const JUNIT_PLATFORM_STANDALONE: &str = "junit-platform-console-standalone";
pub const JUNIT_PLATFORM_VERSION: &str = "1.11.4";

/// Run project tests.
pub async fn test(
    project_dir: &Path,
    target: Option<&str>,
    filter: Option<&str>,
    verbose: bool,
) -> miette::Result<()> {
    use kargo_util::ui::status;

    let build_result = ops_build::build(
        project_dir,
        &BuildOptions {
            target: target.map(String::from),
            verbose,
            quiet: true,
            ..Default::default()
        },
    )
    .await?;

    if !build_result.success {
        return Err(KargoError::Compilation {
            message: "the build failed, so the tests were not run".into(),
        }
        .into());
    }

    // Reuse manifest, lockfile, and preflight from the build result
    let manifest = &build_result.manifest;
    let lockfile = &build_result.lockfile;
    let preflight = &build_result.preflight;

    let discovered = &build_result.discovered;
    let mut test_kotlin_dirs: Vec<PathBuf> = Vec::new();
    for ss in &discovered.test_sources {
        test_kotlin_dirs.extend(ss.kotlin_dirs.clone());
    }
    let test_sources = collect_kotlin_files(&test_kotlin_dirs);

    if test_sources.is_empty() {
        status("Testing", "no test sources found");
        return Ok(());
    }

    status(
        "Testing",
        &format!("{} v{}", manifest.package.name, manifest.package.version),
    );

    let config = match kargo_core::config::GlobalConfig::load() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("Failed to load global config, using defaults: {e}");
            kargo_core::config::GlobalConfig::default()
        }
    };

    let test_classes_dir = build_result.build_dir.join("test-classes");
    std::fs::create_dir_all(&test_classes_dir).map_err(KargoError::Io)?;

    let cp = &build_result.classpath;
    let mut test_classpath = vec![build_result.classes_dir.clone()];

    let gen_base = build_result.build_dir.join("generated");
    for subdir in &["ksp/classes", "kapt/classes"] {
        let dir = gen_base.join(subdir);
        if dir.is_dir() {
            test_classpath.push(dir);
        }
    }

    test_classpath.extend(cp.test_jars.clone());

    let kotlin_lib = preflight.toolchain.home.join("lib");
    for jar_name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS
        .iter()
        .chain(&[
            "kotlin-test.jar",
            "kotlin-test-junit5.jar",
            "kotlin-test-junit.jar",
        ])
    {
        let jar = kotlin_lib.join(jar_name);
        if jar.is_file()
            && !test_classpath
                .iter()
                .any(|p| p.file_name() == jar.file_name())
        {
            test_classpath.push(jar);
        }
    }

    let junit_standalone = ensure_junit_platform(project_dir, lockfile).await?;
    if let Some(ref jar) = junit_standalone {
        test_classpath.push(jar.clone());
    }

    let profile = manifest
        .profile
        .get(&build_result.profile_name)
        .cloned()
        .unwrap_or_else(kargo_core::profile::Profile::dev);

    let mut test_compiler_args = profile.compiler_args.clone();
    crate::ops_build::detect_compiler_plugins(
        lockfile,
        &preflight.toolchain.home,
        &mut test_compiler_args,
    );

    let test_unit = CompilationUnit {
        name: "test".into(),
        target: build_result.target,
        sources: test_sources,
        resource_dirs: discovered
            .test_sources
            .iter()
            .flat_map(|ss| ss.resource_dirs.clone())
            .collect(),
        classpath: test_classpath.clone(),
        output_dir: test_classes_dir.clone(),
        compiler_args: test_compiler_args,
        is_test: true,
        generated_sources: vec![],
        processor_jars: vec![],
    };
    let kotlin_ver = preflight.toolchain.version.to_string();
    let env = BuildEnv::new(
        manifest,
        project_dir,
        &build_result.build_dir,
        build_result.target.kebab_name(),
        &build_result.profile_name,
        &kotlin_ver,
        &preflight.toolchain.home,
        config.build.jobs,
    );

    let fp_dir = fingerprint::storage_dir(
        project_dir,
        build_result.target.kebab_name(),
        &build_result.profile_name,
    );
    let decision = incremental::check(&test_unit, &fp_dir, &kotlin_ver);

    match decision {
        IncrementalDecision::UpToDate => {
            ui::detail("test: up-to-date (skipped)");
        }
        IncrementalDecision::NeedsRebuild(fp) => {
            let build_cache = BuildCache::new(BuildCache::default_path(), None);
            if build_cache.restore(&fp, &test_classes_dir)? {
                ui::detail("test: restored from cache");
                incremental::mark_complete(&fp_dir, "test", &fp, &test_unit, &kotlin_ver)?;
            } else {
                let compiler = CompilerDispatch::resolve(
                    build_result.target,
                    preflight.toolchain.clone(),
                    preflight.jdk.home.clone(),
                    preflight.java_target.clone(),
                );

                let compile_output = compiler.compile(&test_unit, &env)?;
                if !compile_output.success {
                    for d in &compile_output.diagnostics {
                        ui::diagnostic(&format!(
                            "{}: {}",
                            match d.severity {
                                kargo_compiler::unit::DiagnosticSeverity::Error => "error",
                                kargo_compiler::unit::DiagnosticSeverity::Warning => "warning",
                                kargo_compiler::unit::DiagnosticSeverity::Info => "info",
                            },
                            d.message
                        ));
                    }
                    return Err(KargoError::Compilation {
                        message: "the test sources failed to compile".into(),
                    }
                    .into());
                }

                incremental::mark_complete(&fp_dir, "test", &fp, &test_unit, &kotlin_ver)?;
                let _ = build_cache.put(&fp, &test_classes_dir);
            }
        }
    }

    // 5. Run tests using java
    status("Running", &format!("{} test(s)", test_unit.sources.len()));
    let java_bin = kargo_toolchain::sdk::jdk_tool(&preflight.jdk.home, "java");

    let mut run_cp = vec![
        test_classes_dir.to_string_lossy().to_string(),
        build_result.classes_dir.to_string_lossy().to_string(),
    ];

    let resources_dir = build_result.build_dir.join("resources");
    if resources_dir.is_dir() {
        run_cp.push(resources_dir.to_string_lossy().to_string());
    }

    for jar_name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS
        .iter()
        .chain(&[
            "kotlin-test.jar",
            "kotlin-test-junit5.jar",
            "kotlin-test-junit.jar",
        ])
    {
        let jar = kotlin_lib.join(jar_name);
        if jar.is_file() {
            run_cp.push(jar.to_string_lossy().to_string());
        }
    }

    run_cp.push(classpath::to_classpath_string(&cp.test_jars));

    let classpath_str = run_cp.join(if cfg!(windows) { ";" } else { ":" });

    let junit_jar = cp
        .test_jars
        .iter()
        .find(|p| {
            p.file_name()
                .map(|f| {
                    f.to_string_lossy()
                        .contains("junit-platform-console-standalone")
                })
                .unwrap_or(false)
        })
        .cloned()
        .or(junit_standalone);

    let output = if let Some(junit) = junit_jar {
        let mut cmd =
            kargo_util::process::CommandBuilder::new(java_bin.to_string_lossy().to_string())
                .arg("-jar")
                .arg(junit.to_string_lossy().to_string())
                .arg("execute")
                .arg("--class-path")
                .arg(&classpath_str)
                .arg("--scan-class-path");

        if let Some(f) = filter {
            cmd = cmd.arg("--include-classname").arg(f);
        }

        cmd = cmd.env(
            "JAVA_HOME",
            preflight.jdk.home.to_string_lossy().to_string(),
        );
        cmd.exec().map_err(|e| KargoError::ProcessSpawn {
            program: "JUnit".to_string(),
            message: e.to_string(),
        })?
    } else {
        let test_main_classes = detect_test_main_classes(&test_unit.sources, project_dir);

        if test_main_classes.is_empty() {
            return Err(KargoError::NoTestsFound {
                message: "No runnable tests found".to_string(),
                help: "Add `fun main()` to a test file, or depend on \
                       kotlin-test-junit or junit5 to run JUnit tests"
                    .to_string(),
            }
            .into());
        }

        let mut last_output = None;
        for main_class in &test_main_classes {
            if let Some(ref f) = filter {
                if !main_class.contains(f) {
                    continue;
                }
            }

            let cmd =
                kargo_util::process::CommandBuilder::new(java_bin.to_string_lossy().to_string())
                    .arg("-cp")
                    .arg(&classpath_str)
                    .arg(main_class)
                    .env(
                        "JAVA_HOME",
                        preflight.jdk.home.to_string_lossy().to_string(),
                    );

            let result = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
                program: main_class.to_string(),
                message: e.to_string(),
            })?;

            last_output = Some(result);
        }

        last_output.ok_or_else(|| KargoError::NoTestsFound {
            message: "No test classes matched the filter".to_string(),
            help: "The filter is a substring match on the fully qualified test name".to_string(),
        })?
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    ui::relay_stdout(&stdout);
    ui::relay_stderr(&stderr);

    if output.status.success() {
        status("Finished", "test result: ok");
        Ok(())
    } else {
        let code = output.status.code().unwrap_or(1);
        Err(KargoError::TestFailure {
            message: format!("Tests failed (exit code {code})"),
        }
        .into())
    }
}

fn detect_test_main_classes(test_sources: &[PathBuf], project_dir: &Path) -> Vec<String> {
    let mut classes = Vec::new();

    for file in test_sources {
        if let Ok(content) = std::fs::read_to_string(file) {
            if content.contains("fun main(") || content.contains("fun main()") {
                if let Some(class_name) = derive_test_class_name(file, &content, project_dir) {
                    classes.push(class_name);
                }
            }
        }
    }

    classes
}

/// Whether the locked dependencies imply a JUnit-based test runner.
///
/// The console launcher is only worth fetching for a project that actually
/// declares one of these, so this is what decides between the JUnit path and
/// the `fun main()` fallback below.
fn lockfile_needs_junit(lockfile: &kargo_core::lockfile::Lockfile) -> bool {
    lockfile.package.iter().any(|pkg| {
        pkg.name.starts_with("kotlin-test")
            || pkg.name.contains("junit")
            || pkg.name.contains("jupiter")
    })
}

async fn ensure_junit_platform(
    project_dir: &Path,
    lockfile: &kargo_core::lockfile::Lockfile,
) -> miette::Result<Option<PathBuf>> {
    if !lockfile_needs_junit(lockfile) {
        return Ok(None);
    }

    let cache = LocalCache::new(project_dir);

    if let Some(path) = cache.get_jar(
        JUNIT_PLATFORM_GROUP,
        JUNIT_PLATFORM_STANDALONE,
        JUNIT_PLATFORM_VERSION,
        None,
    ) {
        return Ok(Some(path));
    }

    let path = kargo_compiler::plugins::ensure_maven_jar(
        &cache,
        JUNIT_PLATFORM_GROUP,
        JUNIT_PLATFORM_STANDALONE,
        JUNIT_PLATFORM_VERSION,
    )
    .await?;

    Ok(path)
}

fn derive_test_class_name(file: &Path, content: &str, project_dir: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_string_lossy();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("package ") {
            let pkg = trimmed
                .trim_start_matches("package ")
                .trim_end_matches(';')
                .trim();
            return Some(format!("{pkg}.{stem}Kt"));
        }
    }

    let test_roots = [
        project_dir.join("src/test/kotlin"),
        project_dir.join("src/commonTest/kotlin"),
        project_dir.join("src/jvmTest/kotlin"),
    ];

    for root in &test_roots {
        if let Ok(rel) = file.strip_prefix(root) {
            let class = rel
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, ".");
            return Some(format!("{class}Kt"));
        }
    }

    Some(format!("{stem}Kt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kargo_core::lockfile::{LockedPackage, Lockfile};

    fn test_kotlin(project: &Path) -> PathBuf {
        project.join("src").join("test").join("kotlin")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    fn locked(name: &str) -> LockedPackage {
        LockedPackage {
            name: name.into(),
            group: "com.example".into(),
            version: "1.0.0".into(),
            checksum: None,
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }
    }

    // -- lockfile_needs_junit ---------------------------------------------

    #[test]
    fn lockfile_needs_junit_recognises_every_test_framework_spelling() {
        for name in [
            "kotlin-test",
            "kotlin-test-junit5",
            "junit",
            "junit-jupiter-api",
        ] {
            assert!(
                lockfile_needs_junit(&Lockfile {
                    package: vec![locked(name)]
                }),
                "`{name}` means the project runs tests through the JUnit platform"
            );
        }
    }

    #[test]
    fn lockfile_needs_junit_is_false_for_a_project_without_a_test_framework() {
        let lockfile = Lockfile {
            package: vec![locked("kotlinx-coroutines-core")],
        };

        assert!(
            !lockfile_needs_junit(&lockfile),
            "nothing should be downloaded for a project that runs `fun main()` tests"
        );
    }

    #[test]
    fn lockfile_needs_junit_is_false_for_an_empty_lockfile() {
        assert!(!lockfile_needs_junit(&Lockfile { package: vec![] }));
    }

    #[tokio::test]
    async fn ensure_junit_platform_fetches_nothing_without_a_test_framework() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let lockfile = Lockfile {
            package: vec![locked("kotlinx-serialization-json")],
        };

        let jar = ensure_junit_platform(tmp.path(), &lockfile)
            .await
            .expect("declining to fetch is not a failure");

        assert!(
            jar.is_none(),
            "the console launcher is not downloaded for a project that cannot use it"
        );
    }

    #[test]
    fn the_pinned_junit_platform_coordinate_is_complete() {
        // These three constants are joined into a Maven path, so an empty one
        // would produce a URL that 404s only at run time.
        assert_eq!(JUNIT_PLATFORM_GROUP, "org.junit.platform");
        assert_eq!(
            JUNIT_PLATFORM_STANDALONE,
            "junit-platform-console-standalone"
        );
        assert!(
            JUNIT_PLATFORM_VERSION
                .split('.')
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())),
            "the pinned version has to be a plain release version, got \
             `{JUNIT_PLATFORM_VERSION}`"
        );
    }

    // -- derive_test_class_name ------------------------------------------

    #[test]
    fn derive_test_class_name_prefers_the_declared_package() {
        let project = Path::new("/project");
        let file = test_kotlin(project).join("AppTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "package com.example\n\nfun main() {}", project),
            Some("com.example.AppTestKt".to_string()),
            "the package declaration names the class the JVM will load"
        );
    }

    #[test]
    fn derive_test_class_name_falls_back_to_the_path_under_a_test_root() {
        let project = Path::new("/project");
        let file = test_kotlin(project)
            .join("com")
            .join("example")
            .join("AppTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "fun main() {}", project),
            Some("com.example.AppTestKt".to_string()),
            "with no package declaration the directories under the test root name the class"
        );
    }

    #[test]
    fn derive_test_class_name_handles_each_test_root_layout() {
        let project = Path::new("/project");
        for root in ["commonTest", "jvmTest"] {
            let file = project
                .join("src")
                .join(root)
                .join("kotlin")
                .join("SpecTest.kt");
            assert_eq!(
                derive_test_class_name(&file, "fun main() {}", project),
                Some("SpecTestKt".to_string()),
                "src/{root}/kotlin is a recognised test root"
            );
        }
    }

    #[test]
    fn derive_test_class_name_falls_back_to_the_bare_stem_outside_every_root() {
        let project = Path::new("/project");
        let file = project.join("scratch").join("AdHocTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "fun main() {}", project),
            Some("AdHocTestKt".to_string()),
            "a test outside the known roots is assumed to be in the default package"
        );
    }

    // -- detect_test_main_classes -----------------------------------------

    #[test]
    fn detect_test_main_classes_collects_only_files_with_an_entry_point() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let runnable = test_kotlin(project).join("RunnableTest.kt");
        let plain = test_kotlin(project).join("HelperTest.kt");
        write(
            &runnable,
            "package com.example\n\nfun main() {\n    check(true)\n}\n",
        );
        write(&plain, "package com.example\n\nfun helper() {}\n");

        let classes = detect_test_main_classes(&[runnable, plain], project);

        assert_eq!(
            classes,
            vec!["com.example.RunnableTestKt".to_string()],
            "only a test with its own `fun main(` can be launched directly"
        );
    }

    #[test]
    fn detect_test_main_classes_skips_sources_it_cannot_read() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let classes = detect_test_main_classes(&[tmp.path().join("Missing.kt")], tmp.path());

        assert!(
            classes.is_empty(),
            "an unreadable source contributes nothing rather than failing the run"
        );
    }
}
