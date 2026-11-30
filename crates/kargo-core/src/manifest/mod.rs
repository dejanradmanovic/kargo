//! `Kargo.toml` parsing: every section of the manifest and the types each deserializes into.
//!
//! The version catalog's deserialization shims live in `catalog`, and the
//! semantic rules TOML cannot express live in `validate`.

// #131 baseline: delete once this module's public items are documented.
#![allow(missing_docs)]

mod catalog;
mod validate;

pub use catalog::{CatalogConfig, CatalogLibrary, CatalogPlugin};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::dependency::Dependency;
use crate::flavor::FlavorConfig;
use crate::profile::Profile;
use crate::target::TargetConfig;

/// The parsed representation of a `Kargo.toml` file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub package: PackageMetadata,

    #[serde(default)]
    pub targets: BTreeMap<String, TargetConfig>,

    #[serde(default)]
    pub compose: Option<ComposeConfig>,

    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,

    #[serde(default, rename = "dev-dependencies")]
    pub dev_dependencies: BTreeMap<String, Dependency>,

    #[serde(default)]
    pub target: BTreeMap<String, TargetDependencies>,

    #[serde(default)]
    pub flavor: BTreeMap<String, FlavorDependencies>,

    #[serde(default)]
    pub plugins: BTreeMap<String, PluginRef>,

    #[serde(default)]
    pub flavors: Option<FlavorConfig>,

    #[serde(default)]
    pub hooks: BTreeMap<String, Vec<String>>,

    #[serde(default)]
    pub lint: Option<LintConfig>,

    #[serde(default)]
    pub format: Option<FormatConfig>,

    #[serde(default)]
    pub profile: BTreeMap<String, Profile>,

    #[serde(default)]
    pub repositories: BTreeMap<String, RepositoryEntry>,

    #[serde(default)]
    pub workspace: Option<WorkspaceConfig>,

    #[serde(default)]
    pub toolchain: Option<ToolchainConfig>,

    #[serde(default)]
    pub catalog: Option<CatalogConfig>,

    #[serde(default)]
    pub test: Option<TestConfig>,

    #[serde(default)]
    pub signing: Option<SigningConfig>,

    #[serde(default, rename = "package.docker")]
    pub docker: Option<DockerConfig>,

    #[serde(default)]
    pub ksp: BTreeMap<String, Dependency>,

    #[serde(default, rename = "ksp-options")]
    pub ksp_options: BTreeMap<String, String>,

    #[serde(default)]
    pub kapt: BTreeMap<String, Dependency>,

    #[serde(default, rename = "kapt-options")]
    pub kapt_options: BTreeMap<String, String>,

    /// Custom compile-time constants from `[build-config]`.
    ///
    /// These are merged with flavor build-config and emitted as
    /// `const val` fields in the generated `BuildConfig` object.
    /// Values support `${env:VAR}` interpolation (resolved at load time).
    #[serde(default, rename = "build-config")]
    pub build_config: BTreeMap<String, String>,
}

/// Package identity and metadata from the `[package]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageMetadata {
    pub name: String,
    #[serde(default)]
    pub group: Option<String>,
    pub version: String,
    pub kotlin: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default, rename = "main-class")]
    pub main_class: Option<String>,
    #[serde(default, rename = "ksp-version")]
    pub ksp_version: Option<String>,
}

/// Compose Multiplatform configuration from `[compose]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeConfig {
    #[serde(default)]
    pub enabled: bool,
}

/// Per-target dependency overrides from `[target.<name>.dependencies]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetDependencies {
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
}

/// Per-flavor dependency overrides from `[flavor.<name>.dependencies]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorDependencies {
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
}

/// A plugin reference, either a simple ID string or a detailed specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginRef {
    Id(String),
    Detailed { id: String, version: Option<String> },
}

/// Lint configuration from the `[lint]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LintConfig {
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub severity: Option<String>,
}

/// Formatter configuration from the `[format]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatConfig {
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub indent: Option<u32>,
    #[serde(default, rename = "max-line-length")]
    pub max_line_length: Option<u32>,
}

/// A Maven repository reference, either a URL string or a detailed configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RepositoryEntry {
    Url(String),
    Detailed {
        url: String,
        #[serde(default)]
        auth: Option<String>,
        #[serde(default)]
        username: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
}

/// Workspace configuration from the `[workspace]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Per-project toolchain overrides from `[toolchain]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainConfig {
    #[serde(default)]
    pub jdk: Option<String>,
    #[serde(default, rename = "kotlin-mirror")]
    pub kotlin_mirror: Option<String>,
    #[serde(default, rename = "auto-download")]
    pub auto_download: Option<bool>,
}

/// Test configuration from `[test]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestConfig {
    #[serde(default)]
    pub coverage: Option<CoverageConfig>,
}

/// Code coverage configuration from `[test.coverage]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageConfig {
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default, rename = "min-line")]
    pub min_line: Option<u32>,
    #[serde(default, rename = "min-branch")]
    pub min_branch: Option<u32>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Artifact signing configuration from `[signing]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigningConfig {
    #[serde(default, rename = "gpg-key")]
    pub gpg_key: Option<String>,
    #[serde(default, rename = "gpg-password")]
    pub gpg_password: Option<String>,
}

/// Docker packaging configuration from `[package.docker]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerConfig {
    #[serde(default, rename = "base-image")]
    pub base_image: Option<String>,
    #[serde(default)]
    pub ports: Vec<u16>,
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

impl Manifest {
    /// Load and parse a `Kargo.toml` file from the given path.
    ///
    /// Before parsing, `${env:VAR}` references in the manifest content are
    /// resolved using `.kargo.env` (if present alongside `Kargo.toml`) and
    /// process environment variables.
    pub fn from_path(path: &Path) -> miette::Result<Self> {
        let content = std::fs::read_to_string(path).map_err(|e| kargo_util::errors::KargoError::Manifest {
            message: format!("Failed to read {}: {e}", path.display()),
        })?;

        let dir = path.parent().unwrap_or(Path::new("."));
        let env_vars = crate::properties::load_env_file(&dir.join(".kargo.env")).unwrap_or_default();
        let resolved = crate::properties::interpolate(&content, &env_vars);

        let manifest = Self::parse_toml(&resolved)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Parse a `Kargo.toml` from a string (no interpolation).
    pub fn parse_toml(content: &str) -> miette::Result<Self> {
        toml::from_str(content).map_err(|e| {
            kargo_util::errors::KargoError::Manifest {
                message: format!("Failed to parse Kargo.toml: {e}"),
            }
            .into()
        })
    }
}
