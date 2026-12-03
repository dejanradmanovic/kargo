//! `Kargo.toml` parsing: every section of the manifest and the types each deserializes into.
//!
//! The version catalog's deserialization shims live in `catalog`, and the
//! semantic rules TOML cannot express live in `validate`.

mod catalog;
mod validate;

pub use validate::package_name_problem;

pub use catalog::{CatalogConfig, CatalogLibrary, CatalogPlugin};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::dependency::Dependency;
use crate::flavor;
use crate::profile::Profile;
use crate::source_set;
use crate::target;

/// The parsed representation of a `Kargo.toml` file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    /// `[package]`: the project's identity. The only required section.
    pub package: PackageMetadata,

    /// `[targets.<name>]`: what to compile for. A manifest with none builds
    /// for the JVM.
    #[serde(default)]
    pub targets: BTreeMap<String, target::Config>,

    /// `[source-sets.<name>]`: an explicit layout for one source set, for a
    /// project whose directories cannot move to the conventional ones.
    #[serde(default, rename = "source-sets")]
    pub source_sets: BTreeMap<String, source_set::Override>,

    /// `[compose]`: Compose Multiplatform, which adds its own compiler plugin.
    #[serde(default)]
    pub compose: Option<ComposeConfig>,

    /// `[dependencies]`: what the main sources compile and run against.
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,

    /// `[dev-dependencies]`: what only the tests need.
    #[serde(default, rename = "dev-dependencies")]
    pub dev_dependencies: BTreeMap<String, Dependency>,

    /// `[target.<name>.dependencies]`: dependencies for one target only.
    #[serde(default)]
    pub target: BTreeMap<String, TargetDependencies>,

    /// `[flavor.<name>.dependencies]`: dependencies for one flavor only.
    #[serde(default)]
    pub flavor: BTreeMap<String, FlavorDependencies>,

    /// `[plugins]`: compiler and build plugins, by name.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginRef>,

    /// `[flavors]`: the dimensions and flavors variants are built from.
    #[serde(default)]
    pub flavors: Option<flavor::Config>,

    /// `[hooks]`: commands to run at named points in a build.
    #[serde(default)]
    pub hooks: BTreeMap<String, Vec<String>>,

    /// `[lint]`: which rules run, and which are errors.
    #[serde(default)]
    pub lint: Option<LintConfig>,

    /// `[format]`: how `kargo fmt` formats this project.
    #[serde(default)]
    pub format: Option<FormatConfig>,

    /// `[profile.<name>]`: compiler settings per profile. A name not declared
    /// here falls back to the built-in `dev` or `release`.
    #[serde(default)]
    pub profile: BTreeMap<String, Profile>,

    /// `[repositories]`: where to resolve from, in addition to Maven Central.
    #[serde(default)]
    pub repositories: BTreeMap<String, RepositoryEntry>,

    /// `[workspace]`: the member projects, when this manifest is a root.
    #[serde(default)]
    pub workspace: Option<WorkspaceConfig>,

    /// `[toolchain]`: pin the JDK or the Kotlin mirror for this project.
    #[serde(default)]
    pub toolchain: Option<ToolchainConfig>,

    /// `[catalog]`: named versions, libraries and bundles a dependency can
    /// refer to instead of spelling out a version.
    #[serde(default)]
    pub catalog: Option<CatalogConfig>,

    /// `[test]`: how tests are discovered and run.
    #[serde(default)]
    pub test: Option<TestConfig>,

    /// `[signing]`: the keystore releases are signed with.
    #[serde(default)]
    pub signing: Option<SigningConfig>,

    /// `[package.docker]`: how `kargo package` builds a container image.
    #[serde(default, rename = "package.docker")]
    pub docker: Option<DockerConfig>,

    /// `[ksp]`: symbol-processing processors to run.
    #[serde(default)]
    pub ksp: BTreeMap<String, Dependency>,

    /// `[ksp-options]`: options passed through to every KSP processor.
    #[serde(default, rename = "ksp-options")]
    pub ksp_options: BTreeMap<String, String>,

    /// `[kapt]`: annotation processors to run.
    #[serde(default)]
    pub kapt: BTreeMap<String, Dependency>,

    /// `[kapt-options]`: options passed through to every KAPT processor.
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
    /// The project's name. Becomes the output directory and the published
    /// artifact id, so it is restricted to what both accept.
    pub name: String,
    /// The Maven group to publish under.
    #[serde(default)]
    pub group: Option<String>,
    /// The project's version, which must be valid semver.
    pub version: String,
    /// The Kotlin version to compile with. Also decides which compiler is
    /// downloaded when none is installed.
    pub kotlin: String,
    /// A one-line summary, published with the artifact.
    #[serde(default)]
    pub description: Option<String>,
    /// The authors, published with the artifact.
    #[serde(default)]
    pub authors: Vec<String>,
    /// The license identifier, published with the artifact.
    #[serde(default)]
    pub license: Option<String>,
    /// The project's source repository URL.
    #[serde(default)]
    pub repository: Option<String>,
    /// The class `kargo run` starts. Absent means the one source file with a
    /// `fun main` is used instead.
    #[serde(default, rename = "main-class")]
    pub main_class: Option<String>,
    /// The KSP version to use, when it should not follow the Kotlin version.
    #[serde(default, rename = "ksp-version")]
    pub ksp_version: Option<String>,
}

/// Compose Multiplatform configuration from `[compose]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposeConfig {
    /// Whether to add the Compose compiler plugin to the build.
    #[serde(default)]
    pub enabled: bool,
}

/// Per-target dependency overrides from `[target.<name>.dependencies]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetDependencies {
    /// What this target needs on top of `[dependencies]`.
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
}

/// Per-flavor dependency overrides from `[flavor.<name>.dependencies]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorDependencies {
    /// What this flavor needs on top of `[dependencies]`.
    #[serde(default)]
    pub dependencies: BTreeMap<String, Dependency>,
}

/// A plugin reference, either a simple ID string or a detailed specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginRef {
    /// Just the plugin's id, taking whatever version the toolchain ships.
    Id(String),
    /// An id with a version pinned.
    Detailed {
        /// The plugin's id.
        id: String,
        /// The version to use, if it should not follow the toolchain.
        version: Option<String>,
    },
}

/// Lint configuration from the `[lint]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LintConfig {
    /// The rules to run. Empty takes the global config's defaults.
    #[serde(default)]
    pub rules: Vec<String>,
    /// The severity a finding is reported at, which decides whether `kargo
    /// lint` fails the build.
    #[serde(default)]
    pub severity: Option<String>,
}

/// Formatter configuration from the `[format]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormatConfig {
    /// The style to follow, e.g. the Kotlin official style.
    #[serde(default)]
    pub style: Option<String>,
    /// Spaces per indent level.
    #[serde(default)]
    pub indent: Option<u32>,
    /// The column the formatter wraps at.
    #[serde(default, rename = "max-line-length")]
    pub max_line_length: Option<u32>,
}

/// A Maven repository reference, either a URL string or a detailed configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RepositoryEntry {
    /// Just the URL, for a repository that needs no credentials.
    Url(String),
    /// A URL with credentials.
    Detailed {
        /// The repository's base URL.
        url: String,
        /// The name of a `[credentials]` entry in the global config to use,
        /// which keeps the secret out of this file.
        #[serde(default)]
        auth: Option<String>,
        /// The user to authenticate as.
        #[serde(default)]
        username: Option<String>,
        /// The password. `${env:VAR}` is interpolated, and a plain-text one
        /// here is warned about when the manifest is validated.
        #[serde(default)]
        password: Option<String>,
    },
}

/// Workspace configuration from the `[workspace]` section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    /// The member project directories, which may be globs.
    #[serde(default)]
    pub members: Vec<String>,
    /// Directories a `members` glob would otherwise pull in.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Per-project toolchain overrides from `[toolchain]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainConfig {
    /// A JDK for this project, overriding the global config's.
    #[serde(default)]
    pub jdk: Option<String>,
    /// A Kotlin download mirror for this project.
    #[serde(default, rename = "kotlin-mirror")]
    pub kotlin_mirror: Option<String>,
    /// Whether a missing compiler is fetched. Absent follows the global
    /// config, which allows it.
    #[serde(default, rename = "auto-download")]
    pub auto_download: Option<bool>,
}

/// Test configuration from `[test]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestConfig {
    /// `[test.coverage]`: whether coverage is measured, and the floor it has
    /// to clear.
    #[serde(default)]
    pub coverage: Option<CoverageConfig>,
}

/// Code coverage configuration from `[test.coverage]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageConfig {
    /// Which coverage tool to run.
    #[serde(default)]
    pub engine: Option<String>,
    /// The line-coverage percentage below which `kargo test` fails.
    #[serde(default, rename = "min-line")]
    pub min_line: Option<u32>,
    /// The branch-coverage percentage below which `kargo test` fails.
    #[serde(default, rename = "min-branch")]
    pub min_branch: Option<u32>,
    /// Paths left out of the measurement, such as generated sources.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Artifact signing configuration from `[signing]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigningConfig {
    /// The GPG key id to sign published artifacts with.
    #[serde(default, rename = "gpg-key")]
    pub gpg_key: Option<String>,
    /// The key's password. `${env:VAR}` is interpolated, which is how this
    /// stays out of a committed manifest.
    #[serde(default, rename = "gpg-password")]
    pub gpg_password: Option<String>,
}

/// Docker packaging configuration from `[package.docker]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerConfig {
    /// The image to build on, which has to carry a compatible JRE.
    #[serde(default, rename = "base-image")]
    pub base_image: Option<String>,
    /// Ports to expose.
    #[serde(default)]
    pub ports: Vec<u16>,
    /// The command the container runs. Absent runs the project's main class.
    #[serde(default)]
    pub entrypoint: Option<String>,
    /// OCI labels to set on the image.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

impl Manifest {
    /// Load and parse a `Kargo.toml` file from the given path.
    ///
    /// Before parsing, `${env:VAR}` references in the manifest content are
    /// resolved using `.kargo.env` (if present alongside `Kargo.toml`) and
    /// process environment variables.
    ///
    /// # Errors
    ///
    /// `KargoError::Manifest` if the file cannot be read or does not parse,
    /// and whatever [`validate`](Self::validate) rejects.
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
    ///
    /// # Errors
    ///
    /// `KargoError::Manifest` if the content is not valid TOML for a manifest.
    pub fn parse_toml(content: &str) -> miette::Result<Self> {
        toml::from_str(content).map_err(|e| {
            kargo_util::errors::KargoError::Manifest {
                message: format!("Failed to parse Kargo.toml: {e}"),
            }
            .into()
        })
    }
}
