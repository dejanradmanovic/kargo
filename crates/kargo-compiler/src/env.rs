//! Build environment variables set during compilation and hook execution.
//!
//! Provides standardized `KARGO_*` environment variables as defined in
//! Section 12 of the architecture document.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kargo_core::manifest::Manifest;

/// Collected build environment variables.
#[derive(Debug, Clone)]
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
        let BuildFacts {
            manifest,
            project_root,
            build_dir,
            target_name,
            profile,
            kotlin_version,
            toolchain_dir,
            jobs,
        } = *facts;

        let mut vars = HashMap::new();

        // Package variables
        vars.insert("KARGO_MANIFEST_DIR".into(), project_root.to_string_lossy().into());
        vars.insert("KARGO_PKG_NAME".into(), manifest.package.name.clone());
        vars.insert("KARGO_PKG_VERSION".into(), manifest.package.version.clone());

        if let Some((major, rest)) = manifest.package.version.split_once('.') {
            vars.insert("KARGO_PKG_VERSION_MAJOR".into(), major.into());
            if let Some((minor, patch)) = rest.split_once('.') {
                vars.insert("KARGO_PKG_VERSION_MINOR".into(), minor.into());
                vars.insert("KARGO_PKG_VERSION_PATCH".into(), patch.into());
            }
        }

        if let Some(desc) = &manifest.package.description {
            vars.insert("KARGO_PKG_DESCRIPTION".into(), desc.clone());
        }
        if !manifest.package.authors.is_empty() {
            vars.insert("KARGO_PKG_AUTHORS".into(), manifest.package.authors.join(", "));
        }
        if let Some(repo) = &manifest.package.repository {
            vars.insert("KARGO_PKG_REPOSITORY".into(), repo.clone());
        }

        // Build context variables
        vars.insert("KARGO_BUILD_DIR".into(), build_dir.to_string_lossy().into());
        vars.insert("KARGO_TARGET".into(), target_name.into());
        vars.insert("KARGO_PROFILE".into(), profile.into());
        vars.insert("KARGO_JOBS".into(), jobs.to_string());
        vars.insert("KARGO_KOTLIN_VERSION".into(), kotlin_version.into());
        vars.insert("KARGO_TOOLCHAIN_DIR".into(), toolchain_dir.to_string_lossy().into());

        Self {
            vars,
            build_dir: build_dir.to_path_buf(),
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
