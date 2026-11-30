//! The version catalog's wire format.
//!
//! `[catalog]` accepts a version two ways and TOML reports one of them as a
//! nested table, so these types deserialize through shims rather than
//! directly -- see `WireVersion`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version catalog configuration from `[catalog]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogConfig {
    /// Named versions, which a library or plugin refers to by name.
    #[serde(default)]
    pub versions: BTreeMap<String, String>,
    /// Named libraries, referenced from a manifest as `{ catalog = "name" }`.
    #[serde(default)]
    pub libraries: BTreeMap<String, CatalogLibrary>,
    /// Named groups of library names, pulled in together.
    #[serde(default)]
    pub bundles: BTreeMap<String, Vec<String>>,
    /// Named plugins, referenced the same way libraries are.
    #[serde(default)]
    pub plugins: BTreeMap<String, CatalogPlugin>,
}

/// A library entry in the version catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "WireCatalogLibrary")]
pub struct CatalogLibrary {
    /// Maven group id.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The name of a `[catalog.versions]` entry holding the version.
    pub version_ref: Option<String>,
    /// The version spelled out here instead of referenced. Exactly one of
    /// this and `version_ref` is set for a usable entry.
    pub version: Option<String>,
}

/// A plugin entry in the version catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "WireCatalogPlugin")]
pub struct CatalogPlugin {
    /// The plugin's id, as the build looks it up.
    pub id: String,
    /// The name of a `[catalog.versions]` entry holding the version.
    pub version_ref: Option<String>,
}

/// Either `version = "1.2.3"` or `version.ref = "name"`.
///
/// A dotted key inside an inline table is a nested table to TOML, so the form
/// the manifest reference documents --
/// `{ group = "…", artifact = "…", version.ref = "ktor" }` -- arrives here as
/// a map. Deserializing it straight into `Option<String>` failed with
/// "invalid type: map, expected a string", which is what a user following the
/// docs used to get.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum WireVersion {
    Literal(String),
    Ref {
        #[serde(rename = "ref")]
        reference: String,
    },
}

#[derive(Deserialize)]
struct WireCatalogLibrary {
    group: String,
    artifact: String,
    /// The quoted spelling, `"version.ref" = "name"`, which reaches serde as
    /// one literal key rather than a nested table.
    #[serde(default, rename = "version.ref")]
    version_ref: Option<String>,
    #[serde(default)]
    version: Option<WireVersion>,
}

#[derive(Deserialize)]
struct WireCatalogPlugin {
    id: String,
    #[serde(default, rename = "version.ref")]
    version_ref: Option<String>,
    #[serde(default)]
    version: Option<WireVersion>,
}

/// Split a wire `version` into a literal and a reference, keeping an
/// already-parsed `"version.ref"` key if there was one.
fn split_version(version: Option<WireVersion>, version_ref: Option<String>) -> (Option<String>, Option<String>) {
    match version {
        Some(WireVersion::Literal(v)) => (Some(v), version_ref),
        Some(WireVersion::Ref { reference }) => (None, Some(reference)),
        None => (None, version_ref),
    }
}

impl From<WireCatalogLibrary> for CatalogLibrary {
    fn from(wire: WireCatalogLibrary) -> Self {
        let (version, version_ref) = split_version(wire.version, wire.version_ref);
        Self {
            group: wire.group,
            artifact: wire.artifact,
            version_ref,
            version,
        }
    }
}

impl From<WireCatalogPlugin> for CatalogPlugin {
    fn from(wire: WireCatalogPlugin) -> Self {
        let (_, version_ref) = split_version(wire.version, wire.version_ref);
        Self {
            id: wire.id,
            version_ref,
        }
    }
}
