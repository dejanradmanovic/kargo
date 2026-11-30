//! The global `config.toml`: default target, job count, cache location, repositories and the
//! auto-download switch.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Global user configuration loaded from `~/.kargo/config.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalConfig {
    /// How builds run: job count, and the target to build when none is named.
    #[serde(default)]
    pub build: BuildConfig,

    /// Extra Maven repositories by name, added to every project's own.
    #[serde(default)]
    pub repositories: BTreeMap<String, String>,

    /// Credentials per repository name, keyed to match `repositories` and a
    /// project's `[repositories]` alike.
    #[serde(default)]
    pub credentials: BTreeMap<String, CredentialEntry>,

    /// Where downloaded artifacts live and how large that is allowed to get.
    #[serde(default)]
    pub cache: CacheConfig,

    /// Which toolchains to use, and whether to fetch a missing one.
    #[serde(default)]
    pub toolchain: ToolchainGlobalConfig,

    /// Lint defaults for projects that declare none.
    #[serde(default)]
    pub lint: Option<GlobalLintConfig>,

    /// Format defaults for projects that declare none.
    #[serde(default)]
    pub format: Option<GlobalFormatConfig>,
}

/// Build settings from `[build]` in global config.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildConfig {
    /// How many compilations may run at once. Defaults to the machine's
    /// available parallelism, or 4 where that cannot be read.
    #[serde(default = "default_jobs")]
    pub jobs: u32,
    /// The target to build when the manifest declares several and the command
    /// names none.
    #[serde(default, rename = "default-target")]
    pub default_target: Option<String>,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            jobs: default_jobs(),
            default_target: None,
        }
    }
}

fn default_jobs() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheConfig {
    /// Where downloaded artifacts are kept. `~` is expanded.
    #[serde(default = "default_cache_dir")]
    pub dir: String,
    /// A size such as `"5GB"`, past which the cache is pruned. Absent means
    /// it grows unbounded.
    #[serde(default, rename = "max-size")]
    pub max_size: Option<String>,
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

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            dir: default_cache_dir(),
            max_size: None,
            remote: None,
            remote_auth: None,
            remote_push: None,
        }
    }
}

fn default_cache_dir() -> String {
    "~/.kargo/dependencies".to_string()
}

/// Global toolchain settings from `[toolchain]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainGlobalConfig {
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

impl Default for ToolchainGlobalConfig {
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
pub struct GlobalLintConfig {
    /// The rules to run in a project that declares no `[lint]` of its own.
    #[serde(default, rename = "default-rules")]
    pub default_rules: Vec<String>,
}

/// Global format defaults from `[format]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalFormatConfig {
    /// The style to format with in a project that declares no `[format]`.
    #[serde(default)]
    pub style: Option<String>,
}

impl GlobalConfig {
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
