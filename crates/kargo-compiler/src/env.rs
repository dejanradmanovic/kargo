//! Build environment variables set during compilation and hook execution.
//!
//! Provides standardized `KARGO_*` environment variables as defined in
//! Section 12 of the architecture document.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kargo_core::manifest::Manifest;

/// Collected build environment variables.
#[derive(Debug, Clone)]
#[expect(
    clippy::module_name_repetitions,
    reason = "`Build` says this is the build's own environment rather than the process \
              environment a bare `env::Env` would be read as. What it holds is the `KARGO_*` set \
              handed to the compiler and to hooks."
)]
pub struct BuildEnv {
    /// The variables by name, exactly as they are handed to the compiler process.
    pub vars: HashMap<String, String>,
    build_dir: PathBuf,
}

/// What a build's environment is described from.
///
/// Three of these are `&str` that would otherwise sit adjacent in a call --
/// the target, the profile and the Kotlin version -- which a caller can
/// transpose without the compiler noticing.
pub struct BuildFacts<'a> {
    /// Supplies every `KARGO_PKG_*` variable.
    pub manifest: &'a Manifest,
    /// Becomes `KARGO_MANIFEST_DIR`, which is what a hook resolves relative
    /// paths against.
    pub project_root: &'a Path,
    /// `build/<target>/<profile>`, which becomes `KARGO_BUILD_DIR`.
    pub build_dir: &'a Path,
    /// The target's kebab name, e.g. `jvm`.
    pub target_name: &'a str,
    /// The profile's name, e.g. `release`.
    pub profile: &'a str,
    /// The Kotlin version the resolved toolchain reports, which may differ
    /// from the one the manifest asked for.
    pub kotlin_version: &'a str,
    /// The toolchain's root, so a hook can find `kotlinc` without searching.
    pub toolchain_dir: &'a Path,
    /// The build's parallelism, which a hook spawning its own work should
    /// respect rather than pick for itself.
    pub jobs: u32,
}

impl BuildEnv {
    /// Build the environment variable set for a compilation.
    pub fn new(facts: &BuildFacts<'_>) -> Self {
        let mut vars = package_vars(facts.manifest, facts.project_root);
        vars.extend(build_context_vars(facts));

        Self {
            vars,
            build_dir: facts.build_dir.to_path_buf(),
        }
    }

    /// The build directory for this compilation.
    ///
    /// Kept as a path and not read back out of `KARGO_BUILD_DIR`, because a
    /// compiler backend needs somewhere inside the build tree to write an
    /// [argfile](crate::argfile) and `vars` is a child process's view.
    pub fn build_dir(&self) -> &Path {
        &self.build_dir
    }

    /// Set flavor/variant variables if flavors are configured.
    pub fn set_variant(&mut self, variant_name: &str, flavor_values: &[(String, String)]) {
        self.vars.insert("KARGO_VARIANT".into(), variant_name.into());
        for (dimension, value) in flavor_values {
            let key = format!("KARGO_FLAVOR_{}", dimension.to_uppercase());
            self.vars.insert(key, value.clone());
        }
    }

    /// Set build-config entries as `KARGO_BUILD_CONFIG_*` environment variables.
    pub fn set_build_config(&mut self, entries: &[(String, String)]) {
        for (key, value) in entries {
            let env_key = format!("KARGO_BUILD_CONFIG_{key}");
            self.vars.insert(env_key, value.clone());
        }
    }

    /// Return the dependencies directory path.
    pub fn cache_dir(project_root: &Path) -> PathBuf {
        project_root.join(".kargo").join("dependencies")
    }
}

/// What `[package]` contributes: identity, version and the optional metadata.
///
/// The version is also split into its parts, so a hook can branch on a major
/// without parsing the string itself. A version that is not `major.minor.patch`
/// contributes only the parts it has.
fn package_vars(manifest: &Manifest, project_root: &Path) -> HashMap<String, String> {
    let package = &manifest.package;
    let mut vars = HashMap::new();

    vars.insert("KARGO_MANIFEST_DIR".into(), project_root.to_string_lossy().into());
    vars.insert("KARGO_PKG_NAME".into(), package.name.clone());
    vars.insert("KARGO_PKG_VERSION".into(), package.version.clone());

    if let Some((major, rest)) = package.version.split_once('.') {
        vars.insert("KARGO_PKG_VERSION_MAJOR".into(), major.into());
        if let Some((minor, patch)) = rest.split_once('.') {
            vars.insert("KARGO_PKG_VERSION_MINOR".into(), minor.into());
            vars.insert("KARGO_PKG_VERSION_PATCH".into(), patch.into());
        }
    }

    if let Some(desc) = &package.description {
        vars.insert("KARGO_PKG_DESCRIPTION".into(), desc.clone());
    }
    if !package.authors.is_empty() {
        vars.insert("KARGO_PKG_AUTHORS".into(), package.authors.join(", "));
    }
    if let Some(repo) = &package.repository {
        vars.insert("KARGO_PKG_REPOSITORY".into(), repo.clone());
    }

    vars
}

/// What this particular build contributes: where it writes, what it targets,
/// and the toolchain and parallelism it was given.
fn build_context_vars(facts: &BuildFacts<'_>) -> HashMap<String, String> {
    HashMap::from([
        ("KARGO_BUILD_DIR".into(), facts.build_dir.to_string_lossy().into()),
        ("KARGO_TARGET".into(), facts.target_name.into()),
        ("KARGO_PROFILE".into(), facts.profile.into()),
        ("KARGO_JOBS".into(), facts.jobs.to_string()),
        ("KARGO_KOTLIN_VERSION".into(), facts.kotlin_version.into()),
        (
            "KARGO_TOOLCHAIN_DIR".into(),
            facts.toolchain_dir.to_string_lossy().into(),
        ),
    ])
}
