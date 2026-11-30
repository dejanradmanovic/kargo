//! Build flavors and the variants their dimensions combine into.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Flavor configuration from `[flavors]`, defining flavor dimensions and their values.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorConfig {
    /// The dimensions, in the order their flavors appear in a variant name:
    /// `dimensions = ["tier", "env"]` names variants `free-staging-release`.
    pub dimensions: Vec<String>,

    /// The flavor to pick per dimension when none is asked for. Absent means
    /// the first declared flavor of each dimension.
    #[serde(default)]
    pub default: Option<BTreeMap<String, String>>,

    /// Combinations that are not built, each naming the flavors that must not
    /// appear together. A partial combination excludes every variant that
    /// matches it.
    #[serde(default)]
    pub exclude: Vec<BTreeMap<String, String>>,

    /// The flavors themselves, by dimension then by flavor name. Flattened,
    /// because each dimension is its own table under `[flavors]`.
    #[serde(flatten)]
    pub dimension_flavors: BTreeMap<String, BTreeMap<String, FlavorDefinition>>,
}

/// A single flavor's configuration within a dimension.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorDefinition {
    /// Constants added to the generated `BuildConfig` when this flavor is
    /// selected, merged over the project's own `[build-config]`.
    #[serde(default, rename = "build-config")]
    pub build_config: BTreeMap<String, String>,

    /// Appended to the Android application id, which is what lets two
    /// flavors of the same app be installed side by side.
    #[serde(default, rename = "application-id-suffix")]
    pub application_id_suffix: Option<String>,

    /// Signing material for this flavor. Absent uses the project's.
    #[serde(default)]
    pub signing: Option<FlavorSigning>,
}

/// Flavor-specific signing configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlavorSigning {
    /// Path to the keystore holding the signing key.
    pub keystore: Option<String>,
    /// Which key in the keystore to sign with.
    #[serde(rename = "key-alias")]
    pub key_alias: Option<String>,
    /// A command whose output is the store password.
    ///
    /// A command rather than a password so the manifest can be committed:
    /// the secret stays wherever the command reads it from.
    #[serde(rename = "store-password-cmd")]
    pub store_password_cmd: Option<String>,
}

/// A resolved build variant: one flavor per dimension + one profile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BuildVariant {
    /// Map from dimension name to selected flavor name.
    pub flavors: BTreeMap<String, String>,
    /// The profile this variant builds under, which is the last part of its
    /// name.
    pub profile: String,
}

impl BuildVariant {
    /// Returns the variant name as a kebab-case string (e.g., `free-staging-release`).
    pub fn name(&self) -> String {
        let mut parts: Vec<&str> = self.flavors.values().map(|s| s.as_str()).collect();
        parts.push(&self.profile);
        parts.join("-")
    }

    /// Returns the variant name in camelCase (e.g., `freeStagingRelease`).
    pub fn camel_case_name(&self) -> String {
        let mut result = String::new();
        for (i, part) in self.flavors.values().chain(std::iter::once(&self.profile)).enumerate() {
            if i == 0 {
                result.push_str(part);
            } else {
                let mut chars = part.chars();
                if let Some(first) = chars.next() {
                    result.extend(first.to_uppercase());
                    result.extend(chars);
                }
            }
        }
        result
    }
}
