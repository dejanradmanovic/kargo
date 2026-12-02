//! Operation: build and run tests.
//!
//! `test` builds the main sources through `ops_build`, compiles the test
//! source set against that output, and runs it. Each of those is a module:
//! [`junit`] provisions the console launcher, [`jars`] the dev-dependencies,
//! [`compile`] builds the test unit, [`runner`] invokes it, and [`discovery`]
//! finds entry points when there is no launcher to scan with.

mod compile;
mod discovery;
mod jars;
mod junit;
mod runner;

use std::path::{Path, PathBuf};

use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_util::errors::KargoError;
use kargo_util::process::CommandBuilder;
use kargo_util::ui;

use crate::ops_build::{self, BuildOptions, BuildResult};

pub use junit::needs_launcher;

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
    /// The global config, for the job count and the build cache's location.
    config: kargo_core::config::Global,
    /// The daemon the test unit compiles in. `kargo test` compiles twice --
    /// the main sources and then the tests -- so without this it paid
    /// compiler startup twice in one command (kargo#219).
    daemon: Option<kargo_compiler::daemon::Daemon>,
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
    let mut build = build_main(project_dir, target, verbose).await?;

    let sources = collect_kotlin_files(&test_kotlin_dirs(&build));
    if sources.is_empty() {
        ui::status("Testing", "no test sources found");
        return Ok(());
    }

    ui::status(
        "Testing",
        &format!("{} v{}", build.manifest.package.name, build.manifest.package.version),
    );

    // The classpath the build assembled skips whatever the cache was missing,
    // and a build does not fetch dev-dependencies (kargo#225), so anything
    // this fetch brings in has to be assembled in.
    if ensure_dev_dependencies(project_dir, &build).await? {
        build.classpath = kargo_compiler::classpath::assemble(project_dir, &build.lockfile);
    }

    let config = crate::ops_setup::load_config();
    let daemon = config.build.daemon_allowed().then(|| {
        kargo_compiler::daemon::Daemon::for_identity(&kargo_compiler::daemon::Identity {
            kotlin_version: &build.preflight.toolchain.version.to_string(),
            jdk_home: &build.preflight.jdk.home,
            jvm_args: &[],
        })
    });

    let test_classes_dir = build.build_dir.join("test-classes");
    std::fs::create_dir_all(&test_classes_dir).map_err(KargoError::Io)?;

    let session = Session {
        build: &build,
        project_dir,
        test_classes_dir,
        junit_standalone: junit::ensure_junit_platform(project_dir, &build.manifest, &build.lockfile).await?,
        filter,
        config,
        daemon,
    };

    let unit = compile::assemble_unit(&session, sources);
    ui::status("Compiling", &format!("{} test source file(s)", unit.sources.len()));
    compile::compile_if_stale(&session, &unit)?;

    // Counts what Kargo knows -- the files it compiled. The number of tests is
    // the launcher's to report, and it does, in a summary that now arrives as
    // it is produced; the old line here said `N test(s)` about source files and
    // was wrong by a factor of six on the Ktor sample (kargo#188).
    ui::status("Running", &format!("tests from {} file(s)", unit.sources.len()));

    let started = std::time::Instant::now();
    let status = runner::run(&session, &unit).await?;
    runner::report(status, started.elapsed())
}

/// Fetch the dev-dependency jars the cache is missing, under a spinner.
///
/// Spun rather than silent for the same reason the main build is: on a cache
/// that dropped them this is a network wait, and a wait with nothing on the
/// stream is indistinguishable from a hang (kargo#188).
async fn ensure_dev_dependencies(project_dir: &Path, build: &BuildResult) -> miette::Result<bool> {
    let spinner = ui::spinner("Fetching test dependencies...");
    let fetched = jars::ensure_dev_dependencies(project_dir, &build.manifest, &build.lockfile).await;
    spinner.finish_and_clear();
    fetched
}

/// Build the main sources, quietly: this command's own output is the tests'.
///
/// Quiet, but not silent -- a spinner runs for the duration. On a cold tree
/// this is the longer half of a `kargo test`, and it used to pass with nothing
/// printed at all, which is indistinguishable from a hang (kargo#188).
async fn build_main(project_dir: &Path, target: Option<&str>, verbose: bool) -> miette::Result<BuildResult> {
    let spinner = ui::spinner("Building main sources...");
    let built = build_quietly(project_dir, target, verbose).await;
    spinner.finish_and_clear();
    built
}

async fn build_quietly(project_dir: &Path, target: Option<&str>, verbose: bool) -> miette::Result<BuildResult> {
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

#[cfg(test)]
mod tests {
    pub(in crate::ops_test) mod fixture {
        //! A `Session` over a temporary directory.
        //!
        //! A real one needs a completed build, a toolchain and a JDK, so the
        //! classpath and launcher logic had no way to be tested. `BuildResult`'s
        //! fields are all public, so one can be described directly.

        use std::path::{Path, PathBuf};

        use kargo_compiler::classpath::Classpath;
        use kargo_compiler::source_set_discovery::DiscoveredSources;
        use kargo_core::lockfile::Lockfile;
        use kargo_core::manifest::Manifest;
        use kargo_core::target::KotlinTarget;

        use super::Session;
        use crate::ops_build::BuildResult;
        use crate::ops_setup::PreflightResult;

        pub(in crate::ops_test) fn build_result(root: &Path, test_jars: Vec<PathBuf>) -> BuildResult {
            let build_dir = root.join("build").join("jvm").join("dev");
            let toolchain = kargo_toolchain::discovery::ToolchainPaths {
                home: root.join("kotlin"),
                version: kargo_toolchain::version::KotlinVersion::new(2, 3, 0),
                kotlinc: root.join("kotlin").join("bin").join("kotlinc"),
                kotlin_native: None,
            };

            BuildResult {
                target: KotlinTarget::Jvm,
                profile_name: "dev".to_string(),
                classes_dir: build_dir.join("classes"),
                build_dir,
                output_jar: None,
                success: true,
                manifest: Manifest::parse_toml("[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n")
                    .expect("the fixture parses"),
                lockfile: Lockfile { package: vec![] },
                preflight: PreflightResult {
                    jdk: kargo_toolchain::sdk::JdkInfo {
                        home: root.join("jdk"),
                        version: "21".to_string(),
                    },
                    java_target: "21".to_string(),
                    android_sdk: None,
                    xcode: None,
                    toolchain,
                },
                classpath: Classpath {
                    compile_jars: vec![],
                    test_jars,
                    processor_jars: vec![],
                    ksp_jars: vec![],
                    kapt_jars: vec![],
                },
                discovered: DiscoveredSources {
                    main_sources: vec![],
                    test_sources: vec![],
                },
            }
        }

        pub(in crate::ops_test) fn session<'a>(root: &'a Path, build: &'a BuildResult) -> Session<'a> {
            Session {
                build,
                project_dir: root,
                test_classes_dir: build.build_dir.join("test-classes"),
                junit_standalone: None,
                filter: None,
                config: kargo_core::config::Global::default(),
                daemon: None,
            }
        }
    }

    use self::fixture::{build_result, session};
    use super::*;

    #[test]
    fn the_test_source_directories_come_from_every_test_source_set() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut build = build_result(tmp.path(), vec![]);
        let common = tmp.path().join("src").join("commonTest").join("kotlin");
        let jvm = tmp.path().join("src").join("jvmTest").join("kotlin");
        build.discovered.test_sources = vec![
            kargo_core::source_set::SourceSet {
                name: "commonTest".into(),
                kotlin_dirs: vec![common.clone()],
                resource_dirs: vec![],
                depends_on: std::collections::BTreeSet::new(),
            },
            kargo_core::source_set::SourceSet {
                name: "jvmTest".into(),
                kotlin_dirs: vec![jvm.clone()],
                resource_dirs: vec![],
                depends_on: std::collections::BTreeSet::new(),
            },
        ];

        assert_eq!(
            test_kotlin_dirs(&build),
            vec![common, jvm],
            "a KMP project's tests live in several source sets and all of them run"
        );
    }

    #[test]
    fn a_project_with_no_test_source_sets_has_no_test_directories() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);

        assert!(
            test_kotlin_dirs(&build).is_empty(),
            "with nowhere to look for tests the run reports that and stops"
        );
    }

    #[test]
    fn the_job_count_is_always_usable() {
        assert!(
            crate::ops_setup::load_config().build.jobs > 0,
            "a zero job count would stop the compiler doing anything, so the fallback has to be real"
        );
    }

    #[test]
    fn the_kotlin_library_directory_sits_under_the_toolchain_home() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let build = build_result(tmp.path(), vec![]);
        let session = session(tmp.path(), &build);

        assert_eq!(
            session.kotlin_lib(),
            build.preflight.toolchain.home.join("lib"),
            "kotlin-test ships beside the stdlib rather than being resolved, so this is where \
             the runtime jars are found"
        );
    }
}
