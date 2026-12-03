//! Embedded project template system for `kargo new` / `kargo init`.
//!
//! Templates are TOML descriptors compiled into the binary via `include_str!`.
//! Each template declares the directories, files, and `Kargo.toml` content to
//! generate for a new project. Simple `{{variable}}` interpolation is performed
//! at render time.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

use kargo_util::errors::KargoError;

use crate::defaults::{
    DEFAULT_ANDROIDX_APPCOMPAT_VERSION, DEFAULT_ANDROID_COMPILE_SDK, DEFAULT_ANDROID_MIN_SDK,
    DEFAULT_ANDROID_TARGET_SDK, DEFAULT_JAVA_TARGET, DEFAULT_KOTLINX_SERIALIZATION_VERSION, DEFAULT_KTOR_VERSION,
    DEFAULT_LOGBACK_VERSION, DEFAULT_SPRING_BOOT_VERSION,
};

/// Metadata about a project template (name, description).
#[derive(Debug, Clone, Deserialize)]
pub struct Meta {
    /// The name `--template` takes, e.g. `kmp`.
    pub name: String,
    /// The one-line summary `kargo new --help` lists.
    pub description: String,
}

/// The manifest section — raw `Kargo.toml` content with `{{variable}}` placeholders.
#[derive(Debug, Clone, Deserialize)]
pub struct ManifestSource {
    /// The `Kargo.toml` to write, with `{{variable}}` placeholders still in
    /// it. Interpolation happens during scaffolding.
    pub content: String,
}

/// A directory to create during project scaffolding.
#[derive(Debug, Clone, Deserialize)]
pub struct DirectoryEntry {
    /// Path relative to the project root. Created even when empty, because a
    /// source set's directory is what makes the layout discoverable.
    pub path: String,
}

/// A file to create during project scaffolding, with interpolated content.
#[derive(Debug, Clone, Deserialize)]
pub struct FileEntry {
    /// Path relative to the project root, which may name directories that
    /// `directories` does not.
    pub path: String,
    /// The file's contents, with `{{variable}}` placeholders interpolated as
    /// it is written.
    pub content: String,
}

/// A complete project template parsed from a TOML descriptor.
#[derive(Debug, Clone, Deserialize)]
pub struct Project {
    /// What the template is called and what it is for.
    pub template: Meta,
    /// The manifest it writes.
    pub manifest: ManifestSource,
    /// Directories to create, in order.
    #[serde(default)]
    pub directories: Vec<DirectoryEntry>,
    /// Files to write, in order.
    #[serde(default)]
    pub files: Vec<FileEntry>,
}

/// Variables available for `{{variable}}` interpolation in template content.
pub struct Context {
    vars: BTreeMap<String, String>,
}

impl Context {
    /// Create a context with the standard project variables.
    ///
    /// Every version other than `kotlin_version` is seeded from
    /// [`crate::defaults`]; override any of them with
    /// [`Context::set`] if a project needs different values.
    pub fn new(project_name: &str, kotlin_version: &str) -> Self {
        let mut vars = BTreeMap::new();
        vars.insert("project_name".to_string(), project_name.to_string());
        vars.insert("kotlin_version".to_string(), kotlin_version.to_string());
        vars.insert("java_target".to_string(), DEFAULT_JAVA_TARGET.to_string());
        vars.insert("android_min_sdk".to_string(), DEFAULT_ANDROID_MIN_SDK.to_string());
        vars.insert("android_target_sdk".to_string(), DEFAULT_ANDROID_TARGET_SDK.to_string());
        vars.insert(
            "android_compile_sdk".to_string(),
            DEFAULT_ANDROID_COMPILE_SDK.to_string(),
        );
        vars.insert(
            "androidx_appcompat_version".to_string(),
            DEFAULT_ANDROIDX_APPCOMPAT_VERSION.to_string(),
        );
        vars.insert("ktor_version".to_string(), DEFAULT_KTOR_VERSION.to_string());
        vars.insert(
            "kotlinx_serialization_version".to_string(),
            DEFAULT_KOTLINX_SERIALIZATION_VERSION.to_string(),
        );
        vars.insert("logback_version".to_string(), DEFAULT_LOGBACK_VERSION.to_string());
        vars.insert(
            "spring_boot_version".to_string(),
            DEFAULT_SPRING_BOOT_VERSION.to_string(),
        );
        Self { vars }
    }

    /// Add a custom variable to the context.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.vars.insert(key.into(), value.into());
    }
}

/// Replace all `{{key}}` placeholders in `input` with values from `ctx`.
/// Unknown keys are replaced with an empty string.
pub fn interpolate(input: &str, ctx: &Context) -> String {
    let mut result = input.to_string();
    for (key, value) in &ctx.vars {
        let placeholder = format!("{{{{{}}}}}", key);
        result = result.replace(&placeholder, value);
    }
    result
}

impl Project {
    /// Parse a template from a TOML string.
    ///
    /// # Errors
    ///
    /// `KargoError::Template` if the string is not valid TOML for a template.
    pub fn parse_toml(toml_str: &str) -> miette::Result<Self> {
        toml::from_str(toml_str).map_err(|e| {
            KargoError::Template {
                message: format!("failed to parse: {e}"),
            }
            .into()
        })
    }

    /// Render the full template (directories, source files, and core files)
    /// into a directory. Used by `kargo new`.
    ///
    /// # Errors
    ///
    /// `KargoError::Io` if a directory or file cannot be created or written.
    pub fn render(&self, root: &Path, ctx: &Context) -> miette::Result<()> {
        for dir in &self.directories {
            let path = root.join(&dir.path);
            std::fs::create_dir_all(&path).map_err(KargoError::Io)?;
        }

        self.write_core_files(root, ctx, false)?;

        for file in &self.files {
            let path = root.join(&file.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(KargoError::Io)?;
            }
            let content = interpolate(&file.content, ctx);
            std::fs::write(&path, content).map_err(KargoError::Io)?;
        }

        Ok(())
    }

    /// Render only the core project files (`Kargo.toml`, `Kargo.lock`,
    /// `.kargo.env`, `.gitignore`) plus any template-defined non-source files,
    /// without creating source directories or sample source files. Used by
    /// `kargo init` on an existing project.
    ///
    /// Existing files are never overwritten.
    ///
    /// # Errors
    ///
    /// `KargoError::Io` if a file cannot be created or written.
    pub fn render_core_only(&self, root: &Path, ctx: &Context) -> miette::Result<()> {
        self.write_core_files(root, ctx, true)?;
        self.write_non_source_files(root, ctx, true)
    }

    fn write_core_files(&self, root: &Path, ctx: &Context, skip_existing: bool) -> miette::Result<()> {
        let write = |path: std::path::PathBuf, content: &str| -> miette::Result<()> {
            if skip_existing && path.exists() {
                return Ok(());
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(KargoError::Io)?;
            }
            std::fs::write(&path, content).map_err(KargoError::Io)?;
            Ok(())
        };

        write(root.join("Kargo.toml"), &interpolate(&self.manifest.content, ctx))?;

        write(
            root.join("Kargo.lock"),
            "# This file is auto-generated by Kargo. Commit it for applications.\n",
        )?;

        write(root.join(".gitignore"), "build/\n.kargo/\n.kargo.env\n")?;

        write(
            root.join(".kargo.env"),
            "# Build secrets and credentials (this file is gitignored)\n\
             # Values here are available via ${env:VAR} in Kargo.toml\n\
             # and as regular env vars during builds, hooks, and plugins.\n",
        )?;

        Ok(())
    }

    fn write_non_source_files(&self, root: &Path, ctx: &Context, skip_existing: bool) -> miette::Result<()> {
        for file in &self.files {
            if file.path.starts_with("src/") {
                continue;
            }
            let path = root.join(&file.path);
            if skip_existing && path.exists() {
                continue;
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(KargoError::Io)?;
            }
            let content = interpolate(&file.content, ctx);
            std::fs::write(&path, content).map_err(KargoError::Io)?;
        }
        Ok(())
    }
}

/// Registry of all built-in project templates.
pub struct Registry {
    templates: BTreeMap<String, Project>,
}

impl Registry {
    /// Build the registry from all embedded template TOML files.
    ///
    /// # Errors
    ///
    /// `KargoError::Template` if an embedded template does not parse, which
    /// means the shipped TOML is broken rather than anything the caller did.
    pub fn new() -> miette::Result<Self> {
        let raw_templates: Vec<(&str, &str)> = vec![
            ("jvm", include_str!("../templates/jvm.toml")),
            ("lib", include_str!("../templates/lib.toml")),
            ("kmp", include_str!("../templates/kmp.toml")),
            ("cmp", include_str!("../templates/cmp.toml")),
            ("android", include_str!("../templates/android.toml")),
            ("ktor", include_str!("../templates/ktor.toml")),
            ("spring", include_str!("../templates/spring.toml")),
        ];

        let mut templates = BTreeMap::new();
        for (name, src) in raw_templates {
            let tmpl = Project::parse_toml(src).map_err(|_| KargoError::Template {
                message: format!("built-in template `{name}` is malformed"),
            })?;
            templates.insert(name.to_string(), tmpl);
        }

        Ok(Self { templates })
    }

    /// Look up a template by name.
    pub fn get(&self, name: &str) -> Option<&Project> {
        self.templates.get(name)
    }

    /// List all available template names with descriptions.
    pub fn list(&self) -> Vec<(&str, &str)> {
        self.templates
            .iter()
            .map(|(k, v)| (k.as_str(), v.template.description.as_str()))
            .collect()
    }

    /// Return all valid template names (for CLI validation).
    pub fn names(&self) -> Vec<&str> {
        self.templates.keys().map(|k| k.as_str()).collect()
    }
}
