//! Compiling through the Kotlin Build Tools API, which recompiles only what a
//! change reached.
//!
//! The `kotlinc` launcher has no incremental compilation: its
//! `-Xenable-incremental-compilation` flag writes no state and changes
//! nothing, so every build that compiles at all compiles the whole source set
//! (kargo#215). The mechanism Gradle's Kotlin plugin uses lives in the Build
//! Tools API instead, which tracks declaration-level dependencies and so can
//! recompile one file and the files that referenced what changed.
//!
//! The API is Java, so the pieces are: [`provision`] fetches its jars,
//! [`shim`] builds the JVM entry point that calls it, [`spec`] describes one
//! compilation to that shim, and [`state`] owns the caches it keeps between
//! builds. This module runs them.
//!
//! Experimental, and selected by `[build] compiler-backend = "build-tools"`.
//! Anything that stops the backend running is reported as
//! [`Outcome::Unavailable`] so the caller can fall back to `kotlinc`: a backend
//! that cannot be provisioned must not be the reason a build fails.

pub mod provision;
mod shim;
mod spec;
pub mod state;

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

use crate::env::BuildEnv;
use crate::unit::{CompilationOutput, CompilationUnit};

pub use provision::provisioned_jars;

/// Exit code the shim uses for "the backend could not run".
const EXIT_BACKEND_ERROR: i32 = 2;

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
}

/// One compilation, as the backend needs it described.
pub struct Job<'a> {
    /// The unit being compiled.
    pub unit: &'a CompilationUnit,
    /// Its sources, already expanded, so a caller that had to look at the list
    /// first does not walk the generated directories twice.
    pub sources: &'a [PathBuf],
    /// The `-jvm-target` value.
    pub java_target: &'a str,
    /// The project root.
    pub project_dir: &'a Path,
    /// Where the incremental state for this unit lives, from
    /// [`state::storage_dir`].
    pub state_dir: &'a Path,
    /// The hash of everything but the sources, from
    /// [`fingerprint::settings_hash`](crate::fingerprint::settings_hash).
    /// Changing it discards the state.
    pub settings: &'a str,
}

/// What came of asking the backend to compile.
pub enum Outcome {
    /// The compiler ran. Whether it succeeded is on the output.
    Compiled(CompilationOutput),
    /// The backend could not run, and why. The caller falls back to `kotlinc`.
    Unavailable(String),
}

impl Toolchain {
    /// Compile one unit incrementally against the state of previous builds.
    pub fn compile(&self, job: Job<'_>, env: &BuildEnv) -> miette::Result<Outcome> {
        let output_dir = &job.unit.output_dir;
        std::fs::create_dir_all(output_dir).map_err(KargoError::Io)?;
        let work_dir = state::prepare(job.state_dir, job.settings, output_dir)?;

        // The same arguments `kotlinc` would be given, minus the sources: the
        // API takes those as a list of its own, and the backend must not see a
        // different argument list than the CLI path would have used.
        let args = crate::kotlinc::build_args(job.unit, &[], job.java_target, output_dir);

        let spec_file = spec::Spec {
            implementation: &self.implementation,
            sources: job.sources,
            output_dir,
            work_dir: &work_dir,
            project_dir: job.project_dir,
            build_dir: env.build_dir(),
            args: &args,
        }
        .write(&env.build_dir().join(format!("bta-{}-spec.txt", job.unit.name)))?;

        self.run(&spec_file, env, output_dir)
    }

    fn run(&self, spec_file: &Path, env: &BuildEnv, output_dir: &Path) -> miette::Result<Outcome> {
        let classpath = crate::classpath::to_classpath_string(&self.launcher);
        tracing::debug!("build-tools shim: {} -cp {classpath}", self.java.display());

        let mut cmd = kargo_util::process::CommandBuilder::new(self.java.to_string_lossy().to_string())
            .arg("-cp")
            .arg(classpath)
            .arg(shim::MAIN_CLASS)
            .arg(spec_file.to_string_lossy().to_string());
        for (key, value) in &env.vars {
            cmd = cmd.env(key, value);
        }

        let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
            program: "java".to_string(),
            message: e.to_string(),
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.code() == Some(EXIT_BACKEND_ERROR) {
            return Ok(Outcome::Unavailable(backend_error(&stdout, &stderr)));
        }

        // The shim prints diagnostics in kotlinc's own format, so this is the
        // same parser the CLI path uses rather than a second one that could
        // disagree with it.
        Ok(Outcome::Compiled(CompilationOutput {
            classes_dir: output_dir.to_path_buf(),
            success: output.status.success(),
            diagnostics: crate::kotlinc::parse_diagnostics(&stdout, &stderr),
        }))
    }
}

/// The first line of the shim's own failure, which is the one that says what
/// went wrong; the stack trace below it is for `-v`.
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
