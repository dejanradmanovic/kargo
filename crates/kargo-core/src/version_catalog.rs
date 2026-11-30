//! Version catalogs: resolving each library entry's version, by reference or directly.

use crate::manifest::CatalogConfig;

/// Resolved version catalog entry with the actual version string.
#[derive(Debug, Clone)]
pub struct ResolvedCatalogEntry {
    /// The Maven group id.
    pub group: String,
    /// The Maven artifact id.
    pub artifact: String,
    /// The version, with any `version.ref` already substituted.
    pub version: String,
}

/// Resolve all catalog library entries by substituting version refs.
pub fn resolve_catalog(catalog: &CatalogConfig) -> Vec<(String, ResolvedCatalogEntry)> {
    let mut entries = Vec::new();
    for (name, lib) in &catalog.libraries {
        let version = if let Some(ref vref) = lib.version_ref {
            catalog.versions.get(vref).cloned().unwrap_or_default()
        } else {
            lib.version.clone().unwrap_or_default()
        };
        entries.push((
            name.clone(),
            ResolvedCatalogEntry {
                group: lib.group.clone(),
                artifact: lib.artifact.clone(),
                version,
            },
        ));
    }
    entries
}
