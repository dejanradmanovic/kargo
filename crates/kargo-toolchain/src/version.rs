//! Kotlin version parsing and management.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use semver::Version;
use serde::{Deserialize, Serialize};

/// A parsed Kotlin compiler version backed by semver.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
#[expect(
    clippy::module_name_repetitions,
    reason = "the clippy-legal `version::Version` would shadow the `semver::Version` this type \
              wraps, inside the module that wraps it -- and at a call site the name has to say which \
              version it is: the compiler's, not an artifact's."
)]
pub struct KotlinVersion(Version);

impl KotlinVersion {
    /// A version from its three parts.
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self(Version::new(major, minor, patch))
    }

    /// Read the `kotlin` field from a `Kargo.toml` at the given path.
    ///
    /// # Errors
    ///
    /// `KargoError::Toolchain` if the file cannot be read, does not parse, or
    /// names a version that is not semver.
    pub fn from_manifest(path: &Path) -> miette::Result<Self> {
        let content = std::fs::read_to_string(path).map_err(|e| kargo_util::errors::KargoError::Toolchain {
            message: format!("Failed to read {}: {e}", path.display()),
        })?;

        #[derive(Deserialize)]
        struct Partial {
            package: PartialPackage,
        }
        #[derive(Deserialize)]
        struct PartialPackage {
            kotlin: String,
        }

        let parsed: Partial = toml::from_str(&content).map_err(|e| kargo_util::errors::KargoError::Toolchain {
            message: format!("Failed to parse {}: {e}", path.display()),
        })?;

        Self::from_str(&parsed.package.kotlin).map_err(|e| {
            kargo_util::errors::KargoError::Toolchain {
                message: format!("Invalid kotlin version '{}': {e}", parsed.package.kotlin),
            }
            .into()
        })
    }

    /// The major version, which decides language-level compatibility.
    pub fn major(&self) -> u64 {
        self.0.major
    }

    /// The minor version, which is what a KSP release is paired with.
    pub fn minor(&self) -> u64 {
        self.0.minor
    }

    /// The patch version.
    pub fn patch(&self) -> u64 {
        self.0.patch
    }
}

impl fmt::Display for KotlinVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for KotlinVersion {
    type Err = semver::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Version::parse(s).map(Self)
    }
}

impl From<Version> for KotlinVersion {
    fn from(v: Version) -> Self {
        Self(v)
    }
}
