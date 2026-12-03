//! The standard KMP source set hierarchy: which intermediate set each target
//! sits under.
//!
//! `CHILDREN_OF` below is the graph, and the reference documentation draws it.

use std::collections::HashMap;

/// Each source set's parent. `common` is the root and has none.
pub struct SourceSetHierarchy {
    parent: HashMap<&'static str, &'static str>,
}

impl SourceSetHierarchy {
    /// Build the standard Kotlin hierarchy.
    pub fn standard() -> Self {
        // Each row is one parent and the source sets directly under it.
        // Inverted into child -> parent below, which is the direction every
        // lookup goes.
        const CHILDREN_OF: &[(&str, &[&str])] = &[
            ("common", &["jvm", "android", "jsAndWasm", "native"]),
            ("jsAndWasm", &["js", "wasmJs", "wasmWasi"]),
            ("native", &["apple", "linux", "mingw", "androidNative"]),
            ("apple", &["ios", "macos", "tvos", "watchos"]),
            ("ios", &["iosArm64", "iosSimulatorArm64", "iosX64"]),
            ("macos", &["macosArm64", "macosX64"]),
            ("tvos", &["tvosArm64", "tvosSimulatorArm64"]),
            ("watchos", &["watchosArm64", "watchosSimulatorArm64"]),
            ("linux", &["linuxX64", "linuxArm64"]),
            ("mingw", &["mingwX64"]),
            ("androidNative", &["androidNativeArm64", "androidNativeX64"]),
        ];

        let parent = CHILDREN_OF
            .iter()
            .flat_map(|(parent, children)| children.iter().map(move |child| (*child, *parent)))
            .collect();

        Self { parent }
    }

    /// Walk from a leaf source set up to `common`, returning all
    /// intermediate source set names in order from leaf to root.
    ///
    /// For example, `ancestors_of("iosArm64")` returns
    /// `["ios", "apple", "native", "common"]`.
    pub fn ancestors_of(&self, source_set: &str) -> Vec<&'static str> {
        let mut ancestors = Vec::new();
        let mut current = source_set;
        while let Some(&p) = self.parent.get(current) {
            ancestors.push(p);
            current = p;
        }
        ancestors
    }

    /// Walk from `common` down to `source_set` inclusive, which is the order
    /// the sets are compiled and the order their resources merge in.
    ///
    /// For example, `chain_of("iosArm64")` returns
    /// `["common", "native", "apple", "ios", "iosArm64"]`.
    pub fn chain_of<'a>(&self, source_set: &'a str) -> Vec<&'a str> {
        let mut chain: Vec<&'a str> = self.ancestors_of(source_set);
        chain.reverse();
        chain.push(source_set);
        chain
    }

    /// Collect the intermediate source sets a set of leaf targets implies,
    /// each parent ahead of its children.
    ///
    /// For example, given `["iosArm64", "macosArm64", "jvm"]`, returns
    /// `["common", "native", "apple", "ios", "macos"]`.
    pub fn intermediates_for(&self, source_set_names: &[&str]) -> Vec<&'static str> {
        let mut found: Vec<&'static str> = source_set_names
            .iter()
            .flat_map(|name| self.ancestors_of(name))
            .collect();

        // Depth first so a caller adding them in order never names a parent
        // that is not there yet; the name breaks the tie only to keep the
        // result stable.
        found.sort_unstable_by_key(|name| (self.ancestors_of(name).len(), *name));
        found.dedup();
        found
    }
}
