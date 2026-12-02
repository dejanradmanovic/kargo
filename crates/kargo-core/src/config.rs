//! The global `config.toml`: default target, job count, cache location, repositories and the
//! auto-download switch.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Global user configuration loaded from `~/.kargo/config.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Global {
    /// How builds run: job count, and the target to build when none is named.
    #[serde(default)]
    pub build: Build,

    /// Extra Maven repositories by name, added to every project's own.
    #[serde(default)]
    pub repositories: BTreeMap<String, String>,

    /// Credentials per repository name, keyed to match `repositories` and a
    /// project's `[repositories]` alike.
    #[serde(default)]
    pub credentials: BTreeMap<String, CredentialEntry>,

    /// Where downloaded artifacts live and how large that is allowed to get.
    #[serde(default)]
    pub cache: Cache,

    /// Which toolchains to use, and whether to fetch a missing one.
    #[serde(default)]
    pub toolchain: Toolchain,

    /// Lint defaults for projects that declare none.
    #[serde(default)]
    pub lint: Option<Lint>,

    /// Format defaults for projects that declare none.
    #[serde(default)]
    pub format: Option<Format>,
}

/// Build settings from `[build]` in global config.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Build {
    /// How many compilations may run at once. Defaults to the machine's
    /// available parallelism, or 4 where that cannot be read.
    #[serde(default = "default_jobs")]
    pub jobs: u32,
    /// The target to build when the manifest declares several and the command
    /// names none.
    #[serde(default, rename = "default-target")]
    pub default_target: Option<String>,
    /// How the Kotlin compiler is invoked, which decides whether a one-file
    /// change recompiles one file or the whole source set.
    #[serde(default, rename = "compiler-backend")]
    pub compiler_backend: CompilerBackend,
    /// Whether compilation reuses a long-lived compiler process. Off leaves
    /// every build paying Kotlin compiler startup.
    #[serde(default = "default_daemon")]
    pub daemon: bool,
}

impl Default for Build {
    fn default() -> Self {
        Self {
            jobs: default_jobs(),
            default_target: None,
            compiler_backend: CompilerBackend::default(),
            daemon: default_daemon(),
        }
    }
}

/// A warm compiler is the point of having one, so it is on unless something
/// says otherwise. `--no-daemon` is the per-build way to say that, and a CI
/// runner that builds once sets this instead.
fn default_daemon() -> bool {
    true
}

fn default_jobs() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
}

/// How a compilation is handed to the Kotlin compiler.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompilerBackend {
    /// Spawn the `kotlinc` launcher with the whole source list. Every build
    /// that compiles at all compiles everything, because the launcher has no
    /// incremental compilation to offer.
    ///
    /// Also where every build lands that the default cannot serve, so this is
    /// the behaviour to fall back to rather than a behaviour to be avoided.
    Cli,
    /// Drive the Kotlin Build Tools API, which recompiles only the files a
    /// change reached.
    ///
    /// The default, but not an unconditional one: it needs Kotlin 2.4 or
    /// later, a JVM target, and jars of its own, and every build it cannot
    /// serve is compiled by [`Cli`](Self::Cli) instead.
    #[default]
    BuildTools,
}

/// The environment variable that overrides `[build] daemon`.
const DAEMON_VAR: &str = "KARGO_NO_DAEMON";

/// The environment variable that overrides `[build] compiler-backend`.
const BACKEND_VAR: &str = "KARGO_COMPILER_BACKEND";

impl Build {
    /// The backend this build uses: `KARGO_COMPILER_BACKEND` when set, else
    /// the configured one.
    ///
    /// The variable exists so the backend can be chosen for one build without
    /// editing a machine-wide file, which is what trying an experimental one
    /// asks for. An unrecognised value is ignored rather than failing the
    /// build, since the configured backend is still a working answer.
    pub fn backend(&self) -> CompilerBackend {
        resolve_backend(self.compiler_backend, std::env::var(BACKEND_VAR).ok().as_deref())
    }

    /// Whether this build may use the compiler daemon.
    ///
    /// `--no-daemon` is the flag, `KARGO_NO_DAEMON` the variable for a CI
    /// runner that cannot pass one, and `[build] daemon = false` the standing
    /// setting. Any of them turning it off is enough: every one of the three
    /// is someone saying they do not want a process left behind.
    pub fn daemon_allowed(&self) -> bool {
        resolve_daemon(
            self.daemon,
            kargo_util::daemon::disabled(),
            std::env::var_os(DAEMON_VAR).is_some(),
        )
    }
}

/// [`Build::daemon_allowed`] with the environment supplied, for the reason
/// [`resolve_backend`] takes its value that way.
fn resolve_daemon(configured: bool, flag: bool, variable: bool) -> bool {
    configured && !flag && !variable
}

/// [`Build::backend`] with the variable's value supplied.
///
/// A function of its two inputs rather than a method reading the environment,
/// because the environment is process-wide: a test that set the variable would
/// decide the backend for every other test sharing the binary.
fn resolve_backend(configured: CompilerBackend, value: Option<&str>) -> CompilerBackend {
    match value.map(str::trim) {
        Some("build-tools") => CompilerBackend::BuildTools,
        Some("cli") => CompilerBackend::Cli,
        None | Some("") => configured,
        Some(other) => {
            tracing::warn!("{BACKEND_VAR}={other:?} is not `cli` or `build-tools`; ignoring it");
            configured
        }
    }
}

/// Credential entry for a named repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CredentialEntry {
    /// The user to authenticate as.
    #[serde(default)]
    pub username: Option<String>,
    /// The password, in the file. `token_cmd` avoids that.
    #[serde(default)]
    pub password: Option<String>,
    /// A command whose output is the token to send, so the secret itself need
    /// not be written here.
    #[serde(default, rename = "token-cmd")]
    pub token_cmd: Option<String>,
}

/// Build cache configuration from `[cache]`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cache {
    /// Where compiled output is kept. A leading `~` is expanded. Absent means
    /// `build-cache` under the Kargo home, which is what `KARGO_HOME` moves.
    #[serde(default)]
    pub dir: Option<String>,
    /// A size such as `"5GB"`, past which the cache is pruned. Absent leaves
    /// the build cache's own 10GB limit in place.
    #[serde(default, rename = "max-size")]
    pub max_size: Option<String>,
    /// Whether a build stores its output here. Absent means it does.
    ///
    /// Reading is unaffected either way: a build still restores from an entry
    /// it finds, so turning this off costs nothing a later build can use.
    #[serde(default)]
    pub write: Option<bool>,
    /// A shared cache to read from, in addition to the local one.
    #[serde(default)]
    pub remote: Option<String>,
    /// How to authenticate to the remote cache.
    #[serde(default, rename = "remote-auth")]
    pub remote_auth: Option<String>,
    /// Whether to upload local results to the remote cache as well as read
    /// from it.
    #[serde(default, rename = "remote-push")]
    pub remote_push: Option<bool>,
}

impl Cache {
    /// Where the build cache lives: `dir` with a leading `~` expanded, or
    /// `<kargo home>/build-cache` when it names nothing.
    ///
    /// This is the one authority on that location -- the build pipeline and
    /// `kargo cache` both read it here, so a configured `dir` cannot end up
    /// honored by one and not the other.
    pub fn dir_path(&self) -> PathBuf {
        match self.dir.as_deref() {
            Some(dir) => expand_tilde(dir),
            None => kargo_util::dirs_path().join("build-cache"),
        }
    }
}

/// Resolve a leading `~` against the user's home directory.
///
/// Only a leading one, and only as a whole path component: a `~` elsewhere in
/// a path is a legal filename character, and so is one in `~foo`.
fn expand_tilde(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => kargo_util::home_path(),
        Some(rest) if rest.starts_with('/') || rest.starts_with('\\') => {
            kargo_util::home_path().join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    }
}

/// Global toolchain settings from `[toolchain]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Toolchain {
    /// A mirror to download Kotlin releases from instead of GitHub, for a
    /// machine that cannot reach it.
    #[serde(default, rename = "kotlin-mirror")]
    pub kotlin_mirror: Option<String>,
    /// Whether a missing Kotlin compiler is fetched rather than reported.
    /// On by default, which is what makes a fresh machine work.
    #[serde(default = "default_auto_download", rename = "auto-download")]
    pub auto_download: bool,
    /// A JDK to use in preference to whatever discovery finds.
    #[serde(default)]
    pub jdk: Option<String>,
}

impl Default for Toolchain {
    fn default() -> Self {
        Self {
            kotlin_mirror: None,
            auto_download: true,
            jdk: None,
        }
    }
}

fn default_auto_download() -> bool {
    true
}

/// Global lint defaults from `[lint]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lint {
    /// The rules to run in a project that declares no `[lint]` of its own.
    #[serde(default, rename = "default-rules")]
    pub default_rules: Vec<String>,
}

/// Global format defaults from `[format]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Format {
    /// The style to format with in a project that declares no `[format]`.
    #[serde(default)]
    pub style: Option<String>,
}

impl Global {
    /// Load the global configuration from `~/.kargo/config.toml`, or return defaults if the file doesn't exist.
    pub fn load() -> miette::Result<Self> {
        let path = Self::default_path();
        if path.is_file() {
            let content = std::fs::read_to_string(&path).map_err(|e| kargo_util::errors::KargoError::Config {
                message: format!("failed to read: {e}"),
            })?;
            toml::from_str(&content).map_err(|e| {
                kargo_util::errors::KargoError::Config {
                    message: format!("failed to parse: {e}"),
                }
                .into()
            })
        } else {
            Ok(Self::default())
        }
    }

    /// Returns the default path to the global config file.
    pub fn default_path() -> PathBuf {
        kargo_util::dirs_path().join("config.toml")
    }
}

/// Returns the path to the Kargo data directory (`~/.kargo/`).
/// Re-exported from `kargo_util` for backward compatibility.
pub fn dirs_path() -> PathBuf {
    kargo_util::dirs_path()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_of_the_three_switches_turns_the_daemon_off() {
        assert!(
            resolve_daemon(true, false, false),
            "a warm compiler is the point, so nothing saying otherwise means yes"
        );
        for (configured, flag, variable) in [(false, false, false), (true, true, false), (true, false, true)] {
            assert!(
                !resolve_daemon(configured, flag, variable),
                "configured={configured} flag={flag} variable={variable} is someone asking for                  no process to be left behind"
            );
        }
    }

    #[test]
    fn the_variable_overrides_the_configured_backend() {
        assert_eq!(
            resolve_backend(CompilerBackend::BuildTools, Some("cli")),
            CompilerBackend::Cli,
            "the variable chooses a backend for one build, the default one included"
        );
        assert_eq!(
            resolve_backend(CompilerBackend::Cli, Some("build-tools")),
            CompilerBackend::BuildTools,
            "trying the experimental backend must not need a machine-wide edit"
        );
    }

    #[test]
    fn an_unset_or_empty_variable_leaves_the_configured_backend() {
        for value in [None, Some(""), Some("  ")] {
            assert_eq!(
                resolve_backend(CompilerBackend::BuildTools, value),
                CompilerBackend::BuildTools,
                "{value:?} is not a choice, so the configured backend stands"
            );
        }
    }

    #[test]
    fn an_unrecognised_variable_is_ignored_rather_than_fatal() {
        assert_eq!(
            resolve_backend(CompilerBackend::BuildTools, Some("gradle")),
            CompilerBackend::BuildTools,
            "the configured backend still works, so a typo must not stop the build"
        );
    }

    #[test]
    fn a_value_is_read_past_its_whitespace() {
        assert_eq!(
            resolve_backend(CompilerBackend::Cli, Some(" build-tools\n")),
            CompilerBackend::BuildTools,
            "a variable set from a script carries whatever whitespace the script left"
        );
    }
}
