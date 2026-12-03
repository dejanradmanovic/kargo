//! Compiling through the Kotlin Build Tools API, which recompiles only what a
//! change reached.
//!
//! The `kotlinc` launcher has no incremental compilation: its
//! `-Xenable-incremental-compilation` flag writes no state and changes
//! nothing, so every build that compiles at all compiles the whole source
//! set. The mechanism Gradle's Kotlin plugin uses lives in the Build Tools
//! API instead, which tracks declaration-level dependencies and so can
//! recompile one file and the files that referenced what changed.
//!
//! The API is Java, so the pieces are: [`provision`] fetches its jars,
//! [`shim`] builds the JVM entry point that calls it, [`spec`] describes one
//! compilation to that shim, [`state`] owns the caches it keeps between
//! builds, and [`crate::daemon`] the JVM it compiles in. This module runs
//! them.
//!
//! The default, and `[build] compiler-backend = "cli"` opts out. Anything that
//! stops the backend running is reported as [`Outcome::Unavailable`] so the
//! caller can fall back to `kotlinc`: being the default, it must never be the
//! thing that fails a build.

pub mod provision;
mod shim;
mod spec;
pub mod state;

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

use crate::env::BuildEnv;
use crate::unit::{CompilationOutput, CompilationUnit};

pub use crate::daemon::Daemon;
pub use provision::provisioned_jars;

// The shim's exit code for "the backend could not run", as against a compile
// that failed on the code.
const EXIT_BACKEND_ERROR: i32 = 2;

// The API is handed no Kotlin home, so a compiler left to add kotlin-stdlib,
// kotlin-script-runtime and kotlin-reflect from one searches a directory it was
// never given and warns three times -- above the error a failing build is
// reporting. Kargo puts the stdlib on the unit's classpath itself, and
// `-kotlin-home` would silence the warnings at the cost of a second copy of it.
const NO_IMPLICIT_JARS: [&str; 2] = ["-no-stdlib", "-no-reflect"];

/// A provisioned backend: the jars, the shim, and the JVM to run them on.
pub struct Toolchain {
    /// `java`, from the JDK the build already uses.
    java: PathBuf,
    /// The classpath the shim itself runs on: its own classes, the API it
    /// calls, and the stdlib that API is written in.
    launcher: Vec<PathBuf>,
    /// The jars the shim loads the API's implementation from. Kept apart from
    /// `launcher` because the API loads them into a classloader of its own.
    implementation: Vec<PathBuf>,
    /// The daemon to compile in, or `None` to compile in the shim's own JVM.
    daemon: Option<Daemon>,
}

/// One compilation, as the backend needs it described.
///
/// The settings hash and the state directory are derived here rather than
/// passed in, which is what keeps a caller from getting the hash wrong -- one
/// that did not match the fingerprint's would discard the incremental state on
/// builds that changed nothing. The sources are passed in because the caller
/// has already expanded them to reach its staleness decision.
pub struct Job<'a> {
    /// The unit being compiled.
    pub unit: &'a CompilationUnit,
    /// The unit's sources, already expanded by the caller that decided the
    /// unit was stale.
    pub sources: &'a [PathBuf],
    /// The `-jvm-target` value.
    pub java_target: &'a str,
    /// The project root, under which the state directory lives.
    pub project_dir: &'a Path,
    /// The profile being built, which separates one state directory from
    /// another alongside the target and the unit.
    pub profile: &'a str,
    /// The compiler version, which is an input to the settings hash.
    pub kotlin_version: &'a str,
}

impl Job<'_> {
    /// Where this unit's incremental state lives.
    ///
    /// Also what `ops_build` discards after a build cache restore, so it is
    /// derived here rather than passed in: two spellings of this path would
    /// have one of them discarding a directory nothing reads.
    pub fn state_dir(&self) -> PathBuf {
        state::storage_dir(
            self.project_dir,
            self.unit.target.kebab_name(),
            self.profile,
            &self.unit.name,
        )
    }
}

/// What came of asking the backend to compile.
#[derive(Debug)]
pub enum Outcome {
    /// The compiler ran. Whether it succeeded is on the output.
    Compiled(CompilationOutput),
    /// The backend could not run, and why. The caller falls back to `kotlinc`.
    Unavailable(String),
}

impl Toolchain {
    /// Compile one unit incrementally against the state of previous builds.
    ///
    /// A backend that could not run is [`Outcome::Unavailable`], not an error:
    /// the caller falls back to `kotlinc`.
    ///
    /// # Errors
    ///
    /// `KargoError::Io` if the output directory, the incremental state or the
    /// spec file cannot be written, and `KargoError::ProcessSpawn` if the shim
    /// cannot be launched.
    pub fn compile(&self, job: Job<'_>, env: &BuildEnv) -> miette::Result<Outcome> {
        let output_dir = &job.unit.output_dir;
        std::fs::create_dir_all(output_dir).map_err(KargoError::Io)?;

        let settings = crate::fingerprint::settings_hash(job.unit, job.kotlin_version);
        let work_dir = state::prepare(&job.state_dir(), &settings, output_dir)?;

        if let Some(daemon) = &self.daemon {
            if let Err(e) = crate::daemon::mark(&daemon.run_dir, &daemon.description) {
                tracing::debug!("could not record what {} holds: {e}", daemon.run_dir.display());
            }
        }

        let args = api_args(job.unit, job.java_target, output_dir);

        let spec_file = spec::Spec {
            implementation: &self.implementation,
            sources: job.sources,
            output_dir,
            work_dir: &work_dir,
            project_dir: job.project_dir,
            build_dir: env.build_dir(),
            args: &args,
            daemon: self.daemon.as_ref(),
        }
        .write(&env.build_dir().join(format!("bta-{}-spec.txt", job.unit.name)))?;

        self.run(&spec_file, env, output_dir)
    }

    fn run(&self, spec_file: &Path, env: &BuildEnv, output_dir: &Path) -> miette::Result<Outcome> {
        let args = self.launch_args(spec_file);
        tracing::debug!("build-tools shim: {} {}", self.java.display(), args.join(" "));

        let mut cmd = kargo_util::process::CommandBuilder::new(self.java.to_string_lossy().to_string());
        for arg in args {
            cmd = cmd.arg(arg);
        }
        for (key, value) in &env.vars {
            cmd = cmd.env(key, value);
        }

        let log = spec_file.with_extension("log");
        let logged = cmd.exec_logging_to(&log).map_err(|e| KargoError::ProcessSpawn {
            program: "java".to_string(),
            message: e.to_string(),
        })?;

        Ok(classify(
            &Completed {
                code: logged.status.code(),
                success: logged.status.success(),
                stdout: &logged.output,
                stderr: "",
            },
            output_dir,
        ))
    }

    fn launch_args(&self, spec_file: &Path) -> Vec<String> {
        vec![
            "-cp".to_string(),
            crate::classpath::to_classpath_string(&self.launcher),
            shim::MAIN_CLASS.to_string(),
            spec_file.to_string_lossy().to_string(),
        ]
    }
}

// `kotlinc`'s arguments for this unit, less the destination and plus the flags
// above. The sources are left out for the same reason the destination is: the
// API takes both as parameters of its own.
fn api_args(unit: &CompilationUnit, java_target: &str, output_dir: &Path) -> Vec<String> {
    let mut args: Vec<String> = NO_IMPLICIT_JARS.iter().map(|flag| (*flag).to_string()).collect();
    args.extend(without_destination(&crate::kotlinc::build_args(
        unit,
        &[],
        java_target,
        output_dir,
    )));
    args
}

// The API carries the destination as a parameter and rejects the flag: today
// with a warning, from Kotlin 2.5 with an error.
fn without_destination(args: &[String]) -> Vec<String> {
    let mut kept = Vec::with_capacity(args.len());
    let mut skip_value = false;
    for arg in args {
        if skip_value {
            skip_value = false;
            continue;
        }
        if arg == "-d" {
            skip_value = true;
            continue;
        }
        kept.push(arg.clone());
    }
    kept
}

struct Completed<'a> {
    code: Option<i32>,
    success: bool,
    stdout: &'a str,
    stderr: &'a str,
}

// The exit code is the whole protocol: the shim separates "the code does not
// compile" from "the backend could not run" so that only the second falls back
// to `kotlinc`. Taking a failed compile for an unavailable backend would compile
// the broken code a second time and report the same errors late.
fn classify(completed: &Completed<'_>, output_dir: &Path) -> Outcome {
    if completed.code == Some(EXIT_BACKEND_ERROR) {
        return Outcome::Unavailable(backend_error(completed.stdout, completed.stderr));
    }

    // The shim prints diagnostics in kotlinc's own format, so this is the same
    // parser the CLI path uses rather than a second one that could disagree
    // with it.
    Outcome::Compiled(CompilationOutput {
        classes_dir: output_dir.to_path_buf(),
        success: completed.success,
        diagnostics: crate::kotlinc::parse_diagnostics(completed.stdout, completed.stderr),
    })
}

// The first line of the shim's own failure is the one that says what went
// wrong; the stack trace below it is for `-v`.
fn backend_error(stdout: &str, stderr: &str) -> String {
    let combined = format!("{stderr}\n{stdout}");
    combined
        .lines()
        .find_map(|line| line.trim().strip_prefix("kargo-bta: "))
        .map(str::to_string)
        .unwrap_or_else(|| "the build-tools shim failed without saying why".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::env::{BuildEnv, BuildFacts};
    use kargo_core::manifest::Manifest;
    use kargo_core::target::KotlinTarget;

    /// A toolchain whose `java` is whatever path is given.
    ///
    /// Provisioning a real one needs jars and a JDK, so everything up to the
    /// spawn -- the state directory, the argument list, the spec the shim
    /// reads -- had no way to be tested. Pointing `java` at nothing reaches
    /// the spawn and fails there, by which time all of it has happened.
    fn toolchain(java: PathBuf) -> Toolchain {
        Toolchain {
            java,
            launcher: vec![PathBuf::from("shim"), PathBuf::from("api.jar")],
            implementation: vec![PathBuf::from("impl.jar")],
            daemon: None,
        }
    }

    /// The same, compiling in a daemon whose run directory is under `root`.
    fn toolchain_with_daemon(java: PathBuf, root: &Path) -> Toolchain {
        Toolchain {
            daemon: Some(crate::daemon::Daemon {
                run_dir: root.join("daemon"),
                idle: std::time::Duration::from_secs(900),
                jvm_args: vec![],
                description: "Kotlin 2.4.21, JDK at /jdks/25".to_string(),
            }),
            ..toolchain(java)
        }
    }

    /// A unit of one source file, writing into `root`.
    fn unit(root: &Path) -> CompilationUnit {
        let source = root.join("Main.kt");
        std::fs::write(&source, "fun main() {}").expect("the temp dir is writable");
        CompilationUnit {
            name: "main".into(),
            target: KotlinTarget::Jvm,
            sources: vec![source],
            resource_dirs: vec![],
            classpath: vec![],
            output_dir: root.join("classes"),
            compiler_args: vec![],
            is_test: false,
            generated_sources: vec![],
            processor_jars: vec![],
        }
    }

    fn env(root: &Path) -> BuildEnv {
        let manifest = Manifest::parse_toml("[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.4.21\"\n")
            .expect("the fixture parses");
        BuildEnv::new(&BuildFacts {
            manifest: &manifest,
            project_root: root,
            build_dir: &root.join("build"),
            target_name: "jvm",
            profile: "dev",
            kotlin_version: "2.4.21",
            toolchain_dir: &root.join("kotlin"),
            jobs: 1,
        })
    }

    fn completed(code: i32, stderr: &str) -> Completed<'_> {
        Completed {
            code: Some(code),
            success: code == 0,
            stdout: "",
            stderr,
        }
    }

    #[test]
    fn the_spec_the_shim_reads_is_written_before_java_is_spawned() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let unit = unit(tmp.path());

        let job = Job {
            unit: &unit,
            sources: &unit.sources,
            java_target: "21",
            project_dir: tmp.path(),
            profile: "dev",
            kotlin_version: "2.4.21",
        };
        let state_dir = job.state_dir();

        let failure = toolchain(tmp.path().join("no-such-java"))
            .compile(job, &env(tmp.path()))
            .expect_err("there is no java at that path");

        assert!(
            format!("{failure:?}").contains("java"),
            "the spawn is what failed, so that is what the message has to name: {failure:?}"
        );
        let spec = tmp.path().join("build").join("bta-main-spec.txt");
        let written = std::fs::read_to_string(&spec).expect("the spec is written before the spawn");
        assert!(
            written.contains("source=")
                && written.contains("work=")
                && written.contains("arg=-jvm-target")
                && written.contains("arg=-no-stdlib"),
            "the shim is given its sources, its state directory and the kotlinc arguments: {written}"
        );
        assert!(
            state_dir.join("work").is_dir(),
            "the state directory is prepared before the compiler is asked to use it"
        );
        assert!(
            unit.output_dir.is_dir(),
            "the compiler is told this path, not asked to make it"
        );
    }

    #[test]
    fn a_daemon_compile_records_what_the_daemon_holds() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let unit = unit(tmp.path());
        let job = Job {
            unit: &unit,
            sources: &unit.sources,
            java_target: "21",
            project_dir: tmp.path(),
            profile: "dev",
            kotlin_version: "2.4.21",
        };

        // Fails at the spawn, by which time the record has been written.
        let _ = toolchain_with_daemon(tmp.path().join("no-such-java"), tmp.path()).compile(job, &env(tmp.path()));

        assert_eq!(
            std::fs::read_to_string(tmp.path().join("daemon").join("kargo-daemon")).ok().as_deref(),
            Some("Kotlin 2.4.21, JDK at /jdks/25"),
            "the API starts the daemon inside the shim, so this is the only place that knows both the directory and what went into it"
        );
    }

    #[test]
    fn the_state_directory_separates_targets_profiles_and_units() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let unit = unit(tmp.path());
        let job = |profile| Job {
            unit: &unit,
            sources: &unit.sources,
            java_target: "21",
            project_dir: Path::new("/p"),
            profile,
            kotlin_version: "2.4.21",
        };

        assert_ne!(
            job("dev").state_dir(),
            job("release").state_dir(),
            "two profiles sharing a working directory would each discard the other's caches"
        );
        assert!(
            job("dev")
                .state_dir()
                .ends_with(Path::new("jvm").join("dev").join("main")),
            "the path is target, profile and unit: {}",
            job("dev").state_dir().display()
        );
    }

    #[test]
    fn the_destination_flag_is_left_off_the_api_arguments() {
        let args = [
            "-d".to_string(),
            "/out".to_string(),
            "-jvm-target".to_string(),
            "21".to_string(),
        ];

        assert_eq!(
            without_destination(&args),
            vec!["-jvm-target".to_string(), "21".to_string()],
            "the API takes the destination as a parameter and makes the flag an error in 2.5"
        );
    }

    #[test]
    fn the_api_is_told_not_to_look_for_the_jars_kargo_supplies() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let unit = unit(tmp.path());

        let args = api_args(&unit, "21", &unit.output_dir);

        for flag in NO_IMPLICIT_JARS {
            assert!(
                args.contains(&flag.to_string()),
                "without {flag} the compiler searches a Kotlin home it was never given and \
                 warns about three missing jars above the error: {args:?}"
            );
        }
        assert!(
            !args.contains(&"-d".to_string()),
            "the destination is still the API's parameter, not a flag: {args:?}"
        );
    }

    #[test]
    fn the_kotlinc_arguments_keep_the_compilers_own_stdlib() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let unit = unit(tmp.path());

        let shared = crate::kotlinc::build_args(&unit, &unit.sources, "21", &unit.output_dir);

        for flag in NO_IMPLICIT_JARS {
            assert!(
                !shared.contains(&flag.to_string()),
                "{flag} belongs to the backend alone: the launcher is given a Kotlin home, and \
                 telling it to skip those jars would drop kotlin-reflect off its classpath"
            );
        }
    }

    #[test]
    fn an_argument_list_with_no_destination_is_untouched() {
        let args = [
            "-jvm-target".to_string(),
            "21".to_string(),
            "-Xjsr305=strict".to_string(),
        ];

        assert_eq!(
            without_destination(&args),
            args.to_vec(),
            "nothing else may be dropped: the two backends have to see the same arguments"
        );
    }

    #[test]
    fn the_launch_args_name_the_shim_and_its_spec() {
        let args = toolchain(PathBuf::from("java")).launch_args(Path::new("/p/spec.txt"));

        assert_eq!(
            args.first().map(String::as_str),
            Some("-cp"),
            "the classpath comes first"
        );
        assert_eq!(
            args.get(2).map(String::as_str),
            Some(shim::MAIN_CLASS),
            "the class to run comes after the classpath, or java reads it as one more entry"
        );
        assert!(
            args.last().is_some_and(|last| last.contains("spec.txt")),
            "the spec file is the shim's only argument: {args:?}"
        );
    }

    #[test]
    fn the_backends_own_exit_code_means_fall_back() {
        let outcome = classify(
            &completed(2, "kargo-bta: NoClassDefFoundError: a/b/C"),
            Path::new("/out"),
        );

        match outcome {
            Outcome::Unavailable(why) => assert!(
                why.contains("NoClassDefFoundError"),
                "the warning explaining the fallback carries the cause: {why}"
            ),
            Outcome::Compiled(_) => panic!("exit 2 is the backend failing, not a compile failing"),
        }
    }

    #[test]
    fn a_failed_compile_is_a_failed_compile_rather_than_a_fallback() {
        let outcome = classify(
            &completed(1, "Main.kt:3:5: error: unresolved reference: nope"),
            Path::new("/out"),
        );

        match outcome {
            Outcome::Compiled(output) => {
                assert!(!output.success, "exit 1 is the code not compiling");
                assert_eq!(
                    output.diagnostics.len(),
                    1,
                    "the shim prints kotlinc's format so the errors are read, not re-run"
                );
                assert_eq!(output.diagnostics[0].file.as_deref(), Some("Main.kt"));
            }
            Outcome::Unavailable(why) => panic!("a broken source file is not an unavailable backend: {why}"),
        }
    }

    #[test]
    fn a_clean_exit_carries_the_warnings_it_printed() {
        let outcome = classify(
            &completed(0, "Main.kt:1:1: warning: unused variable"),
            Path::new("/out"),
        );

        match outcome {
            Outcome::Compiled(output) => {
                assert!(output.success);
                assert_eq!(output.classes_dir, Path::new("/out"));
                assert_eq!(
                    output.diagnostics.len(),
                    1,
                    "a warning on a successful build is still the compiler's to report"
                );
            }
            Outcome::Unavailable(why) => panic!("exit 0 compiled: {why}"),
        }
    }

    #[test]
    fn a_process_killed_without_a_code_is_not_read_as_a_fallback() {
        let outcome = classify(
            &Completed {
                code: None,
                success: false,
                stdout: "",
                stderr: "",
            },
            Path::new("/out"),
        );

        match outcome {
            Outcome::Compiled(output) => assert!(
                !output.success,
                "a killed compiler did not succeed, and it did not report an unusable backend either"
            ),
            Outcome::Unavailable(why) => panic!("only exit {EXIT_BACKEND_ERROR} means that: {why}"),
        }
    }

    #[test]
    fn a_backend_failure_is_summarised_by_its_own_line() {
        let stderr = "kargo-bta: java.lang.NoClassDefFoundError: kotlin/reflect/full/KClasses\n\tat Foo.bar()";

        assert_eq!(
            backend_error("", stderr),
            "java.lang.NoClassDefFoundError: kotlin/reflect/full/KClasses",
            "the fallback warning carries this, so it has to be the cause and not the trace"
        );
    }

    #[test]
    fn a_backend_failure_with_nothing_to_quote_still_says_something() {
        let message = backend_error("", "");

        assert!(
            !message.is_empty(),
            "the warning explaining the fallback cannot be blank"
        );
    }
}
