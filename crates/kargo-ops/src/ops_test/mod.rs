//! Operation: build and run tests.
//!
//! `test` builds the main sources through `ops_build`, compiles the test
//! source set against that output, and runs it. Each of those is a module:
//! [`junit`] provisions the console launcher, [`compile`] builds the test unit,
//! [`runner`] invokes it, and [`discovery`] finds entry points when there is no
//! launcher to scan with.

mod compile;
mod discovery;
mod junit;
mod runner;

use std::path::{Path, PathBuf};

use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_util::errors::KargoError;
use kargo_util::process::CommandBuilder;
use kargo_util::ui;

use crate::ops_build::{self, BuildOptions, BuildResult};

/// Maven group of the JUnit Platform console launcher that `kargo test` runs tests with.
pub const JUNIT_PLATFORM_GROUP: &str = "org.junit.platform";
/// Artifact id of that launcher.
pub const JUNIT_PLATFORM_STANDALONE: &str = "junit-platform-console-standalone";
/// Version of that launcher, pinned here rather than taken from the project's own dependencies.
pub const JUNIT_PLATFORM_VERSION: &str = "1.11.4";

/// One `kargo test` invocation, after the main build has produced its output.
///
/// Grouped because every step below reads most of it, and a step working from
/// a different build result than its neighbours would be testing something
/// other than what was just compiled.
struct Session<'a> {
    build: &'a BuildResult,
    project_dir: &'a Path,
    test_classes_dir: PathBuf,
    /// The launcher jar fetched for this run, if the project needed one.
    junit_standalone: Option<PathBuf>,
    filter: Option<&'a str>,
    jobs: u32,
}

impl Session<'_> {
    /// Where the kotlin-test and stdlib jars live.
    fn kotlin_lib(&self) -> PathBuf {
        self.build.preflight.toolchain.home.join("lib")
    }

    /// A `java` invocation with `JAVA_HOME` already pointed at the right JDK.
    fn java(&self) -> CommandBuilder {
        let java = kargo_toolchain::sdk::jdk_tool(&self.build.preflight.jdk.home, "java");
        CommandBuilder::new(java.to_string_lossy().to_string())
            .env("JAVA_HOME", self.build.preflight.jdk.home.to_string_lossy().to_string())
    }
}

/// Run project tests.
pub async fn test(project_dir: &Path, target: Option<&str>, filter: Option<&str>, verbose: bool) -> miette::Result<()> {
    let build = build_main(project_dir, target, verbose).await?;

    let sources = collect_kotlin_files(&test_kotlin_dirs(&build));
    if sources.is_empty() {
        ui::status("Testing", "no test sources found");
        return Ok(());
    }

    ui::status(
        "Testing",
        &format!("{} v{}", build.manifest.package.name, build.manifest.package.version),
    );

    let test_classes_dir = build.build_dir.join("test-classes");
    std::fs::create_dir_all(&test_classes_dir).map_err(KargoError::Io)?;

    let session = Session {
        build: &build,
        project_dir,
        test_classes_dir,
        junit_standalone: junit::ensure_junit_platform(project_dir, &build.lockfile).await?,
        filter,
        jobs: configured_jobs(),
    };

    let unit = compile::assemble_unit(&session, sources);
    compile::compile_if_stale(&session, &unit)?;

    ui::status("Running", &format!("{} test(s)", unit.sources.len()));
    runner::report(&runner::run(&session, &unit)?)
}

/// Build the main sources, quietly: this command's own output is the tests'.
async fn build_main(project_dir: &Path, target: Option<&str>, verbose: bool) -> miette::Result<BuildResult> {
    let build = ops_build::build(
        project_dir,
        &BuildOptions {
            target: target.map(String::from),
            verbose,
            quiet: true,
            ..Default::default()
        },
    )
    .await?;

    if build.success {
        return Ok(build);
    }

    Err(KargoError::Compilation {
        message: "the build failed, so the tests were not run".into(),
    }
    .into())
}

fn test_kotlin_dirs(build: &BuildResult) -> Vec<PathBuf> {
    build
        .discovered
        .test_sources
        .iter()
        .flat_map(|ss| ss.kotlin_dirs.clone())
        .collect()
}

/// The configured job count, falling back to the default when the global
/// config cannot be read -- a broken config must not stop a test run.
fn configured_jobs() -> u32 {
    match kargo_core::config::GlobalConfig::load() {
        Ok(config) => config.build.jobs,
        Err(e) => {
            tracing::warn!("Failed to load global config, using defaults: {e}");
            kargo_core::config::GlobalConfig::default().build.jobs
        }
    }
}
