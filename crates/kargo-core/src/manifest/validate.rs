//! The manifest rules TOML deserialization cannot express.
//!
//! Every check returns on the first failure, so the order here is the order a
//! user meets the messages in: the package's own fields first, then the
//! sections that reference each other.

use std::collections::{BTreeMap, HashSet};

use kargo_util::errors::KargoError;

use super::{Manifest, PackageMetadata, RepositoryEntry};
use crate::dependency::Dependency;

fn invalid(message: String) -> miette::Report {
    KargoError::Manifest { message }.into()
}

impl Manifest {
    /// Validate semantic constraints that TOML deserialization cannot enforce.
    ///
    /// # Errors
    ///
    /// `KargoError::Manifest` naming the rule that failed: a dependency key
    /// declared in two sections, or a `[package]` name, version, Kotlin
    /// version, group or repository that one of the field rules rejects.
    pub fn validate(&self) -> miette::Result<()> {
        self.package.validate()?;
        self.reject_duplicate_dependencies()?;
        self.warn_about_plaintext_passwords();
        Ok(())
    }

    // A key declared in two sections resolves to two versions of the same
    // thing, with nothing to say which one wins.
    fn reject_duplicate_dependencies(&self) -> miette::Result<()> {
        let sections: &[(&str, &BTreeMap<String, Dependency>)] = &[
            ("dependencies", &self.dependencies),
            ("dev-dependencies", &self.dev_dependencies),
            ("ksp", &self.ksp),
            ("kapt", &self.kapt),
        ];

        let mut seen = HashSet::new();
        for (section, deps) in sections {
            for key in deps.keys() {
                if !seen.insert(key.clone()) {
                    return Err(invalid(format!(
                        "duplicate dependency '{key}' found in [{section}] (already declared in another section)"
                    )));
                }
            }
        }
        Ok(())
    }

    // A warning rather than an error: the password works, it is just committed
    // to the repository along with the manifest.
    fn warn_about_plaintext_passwords(&self) {
        for (name, entry) in &self.repositories {
            let RepositoryEntry::Detailed { password: Some(pw), .. } = entry else {
                continue;
            };
            if !pw.starts_with("${env:") {
                tracing::warn!(
                    "Repository '{name}' has a plain-text password in Kargo.toml. \
                     Consider using ${{env:VAR}} interpolation for security."
                );
            }
        }
    }
}

impl PackageMetadata {
    fn validate(&self) -> miette::Result<()> {
        self.validate_name()?;
        self.validate_version()?;
        self.validate_kotlin()?;
        self.validate_group()?;
        self.validate_repository()
    }

    fn validate_name(&self) -> miette::Result<()> {
        match package_name_problem(&self.name) {
            Some(problem) => Err(invalid(format!("package.name {problem}"))),
            None => Ok(()),
        }
    }

    fn validate_version(&self) -> miette::Result<()> {
        if semver::Version::parse(&self.version).is_err() {
            return Err(invalid(format!(
                "package.version '{}' is not valid semver (expected e.g. 1.0.0)",
                self.version
            )));
        }
        Ok(())
    }

    fn validate_kotlin(&self) -> miette::Result<()> {
        if !is_valid_kotlin_version(&self.kotlin) {
            return Err(invalid(format!(
                "package.kotlin '{}' is not a valid version (expected e.g. 2.3.0 or 2.3)",
                self.kotlin
            )));
        }
        Ok(())
    }

    fn validate_group(&self) -> miette::Result<()> {
        let Some(ref group) = self.group else {
            return Ok(());
        };

        let valid = !group.is_empty()
            && group
                .split('.')
                .all(|segment| !segment.is_empty() && segment.chars().all(is_identifier_char));
        if !valid {
            return Err(invalid(format!(
                "package.group '{group}' is not a valid Maven group ID (expected dot-separated identifiers)"
            )));
        }
        Ok(())
    }

    fn validate_repository(&self) -> miette::Result<()> {
        let Some(ref repo) = self.repository else {
            return Ok(());
        };

        if !repo.starts_with("http://") && !repo.starts_with("https://") {
            return Err(invalid(format!(
                "package.repository '{repo}' must start with http:// or https://"
            )));
        }
        Ok(())
    }
}

/// Why `name` cannot be a `package.name`, or `None` if it can.
///
/// The name becomes a directory name and a Maven artifact id, so it is held to
/// what both accept. `kargo new` asks this of a name typed at its prompt,
/// before there is a manifest to validate.
pub fn package_name_problem(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("must not be empty".to_string());
    }
    if !name.chars().all(is_identifier_char) {
        return Some(format!(
            "'{name}' contains invalid characters (allowed: alphanumeric, '-', '_')"
        ));
    }
    None
}

fn is_identifier_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

fn is_valid_kotlin_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    matches!(parts.len(), 2 | 3)
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}
