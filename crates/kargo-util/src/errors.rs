//! Kargo's error type.
//!
//! Every variant carries a diagnostic code and, where there is a sensible next
//! step, a `help` line that miette prints under the message. A variant exists
//! when it can say something a generic message cannot: which file to look at,
//! which command to run, which tool is missing.
//!
//! [`KargoError::exit_code`] maps a failure onto the process exit status, so
//! scripts can branch on the kind of failure rather than parsing output.

use miette::Diagnostic;
use thiserror::Error;

/// Exit status for a failure with no more specific code.
pub const EXIT_FAILURE: i32 = 1;
/// Exit status for a command invoked incorrectly. Matches clap's own usage exit.
pub const EXIT_USAGE: i32 = 2;
/// Exit status for a malformed manifest, lockfile, or config.
pub const EXIT_MANIFEST: i32 = 3;
/// Exit status for a dependency that could not be resolved.
pub const EXIT_RESOLUTION: i32 = 4;
/// Exit status for a network or repository failure.
pub const EXIT_NETWORK: i32 = 5;
/// Exit status for a missing or unusable toolchain.
pub const EXIT_TOOLCHAIN: i32 = 6;
/// Exit status for code that failed to compile or tests that failed.
///
/// 101 follows Cargo, so a CI script that already special-cases a Rust build
/// failure needs no second rule for a Kotlin one.
pub const EXIT_BUILD: i32 = 101;

/// Unified error type for all Kargo operations.
#[derive(Debug, Error, Diagnostic)]
pub enum KargoError {
    /// I/O operation failed, with no path context to add.
    #[error("I/O error: {0}")]
    #[diagnostic(code(kargo::io))]
    Io(#[from] std::io::Error),

    /// A filesystem operation failed where the path matters.
    #[error("{message}")]
    #[diagnostic(
        code(kargo::fs),
        help("Check that the path exists, is writable, and that the disk is not full")
    )]
    Fs { message: String },

    /// Invalid or malformed manifest (e.g. Kargo.toml).
    #[error("Manifest error: {message}")]
    #[diagnostic(
        code(kargo::manifest),
        help("Check Kargo.toml against the manifest reference: https://dejanradmanovic.github.io/kargo/reference/manifest.html")
    )]
    Manifest { message: String },

    /// The lockfile could not be read, parsed, or written.
    #[error("Lockfile error: {message}")]
    #[diagnostic(
        code(kargo::lockfile),
        help("Delete Kargo.lock and run `kargo lock` to regenerate it")
    )]
    Lockfile { message: String },

    /// The global config at `~/.kargo/config.toml` is unusable.
    #[error("Config error: {message}")]
    #[diagnostic(
        code(kargo::config),
        help("Check ~/.kargo/config.toml, or delete it to fall back to the defaults")
    )]
    Config { message: String },

    /// A project template could not be read or rendered.
    #[error("Template error: {message}")]
    #[diagnostic(
        code(kargo::template),
        help("This is a bug in Kargo; please report it at https://github.com/dejanradmanovic/kargo/issues")
    )]
    Template { message: String },

    /// The requested template does not exist.
    #[error("Unknown template `{name}`")]
    #[diagnostic(
        code(kargo::unknown_template),
        help("Available templates: {available}")
    )]
    UnknownTemplate { name: String, available: String },

    /// The target path is already occupied.
    #[error("{what} already exists")]
    #[diagnostic(
        code(kargo::already_exists),
        help("Pick a different name, or run `kargo init` inside an existing directory")
    )]
    AlreadyExists { what: String },

    /// The command was invoked incorrectly.
    #[error("{message}")]
    #[diagnostic(code(kargo::usage), help("{help}"))]
    Usage { message: String, help: String },

    /// Dependency resolution failed (version conflicts, missing deps, etc.).
    #[error("Dependency resolution failed: {message}")]
    #[diagnostic(
        code(kargo::resolution),
        help("Run `kargo tree --conflicts` to see how versions were resolved")
    )]
    Resolution { message: String },

    /// A dependency was named that the manifest does not declare.
    #[error("Dependency `{name}` is not in Kargo.toml")]
    #[diagnostic(
        code(kargo::dependency_not_found),
        help(
            "Dependencies are addressed by manifest key, not coordinate; `kargo tree` lists them"
        )
    )]
    DependencyNotFound { name: String },

    /// A Maven repository returned something unparseable.
    #[error("Maven metadata error: {message}")]
    #[diagnostic(
        code(kargo::maven_metadata),
        help("The repository may have returned a malformed or partial response; retry, or use --offline to work from the cache")
    )]
    MavenMetadata { message: String },

    /// A downloaded or cached artifact did not match its expected checksum.
    #[error("{message}")]
    #[diagnostic(
        code(kargo::checksum),
        help("The cached artifact may be corrupt; delete .kargo/dependencies and run `kargo fetch` to re-download")
    )]
    Checksum { message: String },

    /// A self-update download could not be verified against the checksums the
    /// release publishes. Distinct from `Checksum`, whose next step is to clear
    /// the artifact cache: here there is nothing cached, the file is a binary
    /// about to replace the running one, and the only safe move is not to
    /// install it.
    #[error("{message}")]
    #[diagnostic(
        code(kargo::self_update_integrity),
        help("The update was not installed. Download it yourself from https://github.com/dejanradmanovic/kargo/releases/latest and check it against sha256sums.txt before replacing the binary")
    )]
    SelfUpdateIntegrity { message: String },

    /// Network request or download failed.
    #[error("Network error: {message}")]
    #[diagnostic(
        code(kargo::network),
        help("Check your connection and proxy settings, or use --offline to build from the cache")
    )]
    Network { message: String },

    /// Toolchain (Kotlin/Java) discovery or configuration failed.
    #[error("Toolchain error: {message}")]
    #[diagnostic(
        code(kargo::toolchain),
        help("Run `kargo toolchain list` to see what is installed, or `kargo self info` for the full environment")
    )]
    Toolchain { message: String },

    /// An executable or JAR that a build step needs is missing.
    #[error("{tool} not found at {path}")]
    #[diagnostic(
        code(kargo::missing_tool),
        help("Run `kargo toolchain install` to repair the toolchain, or set JAVA_HOME if this is a JDK tool")
    )]
    MissingTool { tool: String, path: String },

    /// A child process could not be started.
    #[error("Failed to run {program}: {message}")]
    #[diagnostic(
        code(kargo::process_spawn),
        help("Check that {program} is executable and on PATH; `kargo self info` shows the paths Kargo resolved")
    )]
    ProcessSpawn { program: String, message: String },

    /// Compilation of Kotlin or native code failed.
    #[error("Compilation failed: {message}")]
    #[diagnostic(
        code(kargo::compilation),
        help("Fix the diagnostics printed above; `kargo check` re-runs the type-check alone")
    )]
    Compilation { message: String },

    /// An annotation processor reported an error, or crashed.
    ///
    /// Separate from [`Compilation`](KargoError::Compilation) because the
    /// failing code is a processor the user declared, not the code they wrote:
    /// naming it is the difference between a fixable report and an opaque
    /// javac failure.
    #[error("{processor} failed during annotation processing: {message}")]
    #[diagnostic(
        code(kargo::annotation_processing),
        help("Fix the processor diagnostics printed above. {processor} is declared in Kargo.toml; `kargo tree` shows what it pulls in")
    )]
    AnnotationProcessing { processor: String, message: String },

    /// Tests ran and did not pass.
    #[error("{message}")]
    #[diagnostic(
        code(kargo::test_failure),
        help("Re-run a single test with `kargo test --filter <name>`")
    )]
    TestFailure { message: String },

    /// No tests were discovered or matched.
    #[error("{message}")]
    #[diagnostic(code(kargo::no_tests), help("{help}"))]
    NoTestsFound { message: String, help: String },

    /// `kargo run` could not determine what to execute.
    #[error("Could not determine the main class")]
    #[diagnostic(
        code(kargo::main_class),
        help("Set `main-class` under [package] in Kargo.toml, e.g. main-class = \"com.example.MainKt\"")
    )]
    MainClassNotFound,

    /// The program `kargo run` launched exited non-zero.
    ///
    /// Carries the child's status so [`exit_code`](KargoError::exit_code) can
    /// pass it through, rather than flattening every failure to 1.
    #[error("Program exited with code {code}")]
    #[diagnostic(code(kargo::program_failed))]
    ProgramFailed { code: i32 },

    /// A version string could not be parsed.
    #[error("{message}")]
    #[diagnostic(
        code(kargo::version),
        help("Versions must be semver, e.g. 2.0.21; see https://semver.org")
    )]
    Version { message: String },

    /// The command or target parses but is not built yet.
    ///
    /// `help` says what does work instead, which is the part a caller actually
    /// needs; the status page alone does not tell them what to do right now.
    #[error("{what} is not implemented yet")]
    #[diagnostic(code(kargo::not_implemented), help("{help}"))]
    NotImplemented { what: String, help: String },

    /// Catch-all. Prefer a variant above: it can name a next step, and this
    /// cannot.
    #[error("{message}")]
    #[diagnostic(code(kargo::error))]
    Generic { message: String },
}

impl KargoError {
    /// The process exit status for this failure.
    ///
    /// Lets a script branch on the kind of failure without parsing output. The
    /// codes are documented in the command reference.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage { .. } => EXIT_USAGE,

            Self::Manifest { .. }
            | Self::Lockfile { .. }
            | Self::Config { .. }
            | Self::UnknownTemplate { .. }
            | Self::AlreadyExists { .. }
            | Self::MainClassNotFound => EXIT_MANIFEST,

            Self::Resolution { .. } | Self::DependencyNotFound { .. } => EXIT_RESOLUTION,

            Self::Network { .. }
            | Self::MavenMetadata { .. }
            | Self::Checksum { .. }
            | Self::SelfUpdateIntegrity { .. } => EXIT_NETWORK,

            Self::Toolchain { .. } | Self::MissingTool { .. } | Self::ProcessSpawn { .. } => {
                EXIT_TOOLCHAIN
            }

            Self::Compilation { .. }
            | Self::AnnotationProcessing { .. }
            | Self::TestFailure { .. } => EXIT_BUILD,

            // The program's own status, so `kargo run` is transparent to a
            // caller that checks `$?`. Zero would read as success, so a child
            // that reported failure without a code still fails.
            Self::ProgramFailed { code } => {
                if *code == 0 {
                    EXIT_FAILURE
                } else {
                    *code
                }
            }

            Self::Io(_)
            | Self::Fs { .. }
            | Self::Template { .. }
            | Self::NoTestsFound { .. }
            | Self::Version { .. }
            | Self::NotImplemented { .. }
            | Self::Generic { .. } => EXIT_FAILURE,
        }
    }
}

/// Convenience alias for `miette::Result<T>`.
pub type KargoResult<T> = miette::Result<T>;
