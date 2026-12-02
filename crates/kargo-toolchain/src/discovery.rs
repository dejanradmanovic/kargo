//! Toolchain discovery: find installed Kotlin compilers and resolve binary paths.

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

use crate::install;
use crate::version::KotlinVersion;

/// Paths to compiler binaries within a managed Kotlin toolchain.
#[derive(Debug, Clone)]
pub struct ToolchainPaths {
    /// The distribution's root. `lib/` under it holds the runtime JARs a
    /// compiled program needs.
    pub home: PathBuf,
    /// The version this distribution is, which may differ from what the
    /// manifest asked for if discovery settled on a near match.
    pub version: KotlinVersion,
    /// The `kotlinc` launcher, with the platform's extension already applied.
    pub kotlinc: PathBuf,
    /// The `kotlinc-native` launcher, present only in a distribution that
    /// ships Kotlin/Native.
    pub kotlin_native: Option<PathBuf>,
}

/// Path to a launcher in a Kotlin distribution's `bin/` directory.
///
/// Every launcher ships twice: an extensionless POSIX shell script and a `.bat`
/// wrapper. Only the wrapper is a valid executable image on Windows, so
/// spawning the extensionless name there fails with "not a valid Win32
/// application" instead of running the compiler.
pub fn launcher(kotlin_home: &Path, name: &str) -> PathBuf {
    let bin = kotlin_home.join("bin");
    if cfg!(windows) {
        bin.join(format!("{name}.bat"))
    } else {
        bin.join(name)
    }
}

impl ToolchainPaths {
    fn from_home(home: PathBuf, version: KotlinVersion) -> Self {
        let kotlinc = launcher(&home, "kotlinc");

        // kotlin-native ships as a separate download; it may or may not
        // be present inside the standard compiler distribution.
        let native_candidate = launcher(&home, "kotlinc-native");
        let kotlin_native = if native_candidate.exists() {
            Some(native_candidate)
        } else {
            None
        };

        Self {
            home,
            version,
            kotlinc,
            kotlin_native,
        }
    }
}

/// Resolve a toolchain for the given version.
///
/// 1. If the version is already installed under `~/.kargo/toolchains/`, use it.
/// 2. If `auto_download` is true, download and install it.
/// 3. Otherwise return an error.
///
/// # Errors
///
/// `KargoError::Toolchain` if the version is not installed and `auto_download`
/// is false, or whatever the download and install report when it is true.
pub async fn resolve_toolchain(
    version: &KotlinVersion,
    auto_download: bool,
    mirror: Option<&str>,
) -> miette::Result<ToolchainPaths> {
    let home = install::toolchain_dir(version);

    if home.is_dir() {
        return Ok(ToolchainPaths::from_home(home, version.clone()));
    }

    if auto_download {
        let installed_home = install::kotlin(version, mirror).await?;
        return Ok(ToolchainPaths::from_home(installed_home, version.clone()));
    }

    Err(KargoError::Toolchain {
        message: format!("Kotlin {version} is not installed. Run `kargo toolchain install {version}`"),
    }
    .into())
}

/// Resolve the toolchain for the current project.
///
/// Reads `Kargo.toml` in `project_dir` (or its ancestors) to find the
/// required Kotlin version, then resolves the toolchain.
///
/// # Errors
///
/// `KargoError::Manifest` if no `Kargo.toml` is found or it cannot be read,
/// and whatever [`resolve_toolchain`] reports for the version it names.
pub async fn resolve_project_toolchain(
    project_dir: &std::path::Path,
    auto_download: bool,
    mirror: Option<&str>,
) -> miette::Result<ToolchainPaths> {
    let manifest_path = kargo_util::fs::find_ancestor_with(project_dir, "Kargo.toml")
        .map(|d| d.join("Kargo.toml"))
        .ok_or_else(|| KargoError::Toolchain {
            message: "No Kargo.toml found in this directory or any parent".to_string(),
        })?;

    let version = KotlinVersion::from_manifest(&manifest_path)?;
    resolve_toolchain(&version, auto_download, mirror).await
}
