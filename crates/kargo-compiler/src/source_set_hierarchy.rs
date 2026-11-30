//! Source set hierarchy inference for KMP: appleMain, nativeMain, etc.
//!
//! Defines the standard Kotlin/Native target hierarchy so that intermediate
//! source sets (e.g. `nativeMain`, `appleMain`, `iosMain`) are automatically
//! created and wired when a project declares leaf targets.
//!
//! ```text
//! commonMain
//!   |-- jvmMain
//!   |-- jsMain
//!   |-- wasmJsMain
//!   |-- wasmWasiMain
//!   |-- nativeMain
//!         |-- appleMain
//!         |     |-- iosMain
//!         |     |     |-- iosArm64Main, iosSimulatorArm64Main, iosX64Main
//!         |     |-- macosMain
//!         |     |     |-- macosArm64Main, macosX64Main
//!         |     |-- tvosMain
//!         |     |     |-- tvosArm64Main, tvosSimulatorArm64Main
//!         |     |-- watchosMain
//!         |           |-- watchosArm64Main, watchosSimulatorArm64Main
//!         |-- linuxMain
//!         |     |-- linuxX64Main, linuxArm64Main
//!         |-- mingwMain
//!         |     |-- mingwX64Main
//!         |-- androidNativeMain
//!               |-- androidNativeArm64Main, androidNativeX64Main
//! ```

use std::collections::HashMap;

/// The standard KMP source set hierarchy.
///
/// Maps each intermediate or leaf source set name to its parent.
/// `"commonMain"` is the root and has no parent.
pub struct SourceSetHierarchy {
    /// source_set_name -> parent_source_set_name
    parent: HashMap<&'static str, &'static str>,
}

impl SourceSetHierarchy {
    /// Build the standard Kotlin hierarchy.
    pub fn standard() -> Self {
        /// Each row is one parent and the source sets directly under it, in the
        /// shape the module header draws. Inverted into child -> parent below,
        /// which is the direction every lookup goes.
        const CHILDREN_OF: &[(&str, &[&str])] = &[
            ("common", &["jvm", "android", "js", "wasmJs", "wasmWasi", "native"]),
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

    /// Collect all unique intermediate source sets needed for a set of
    /// leaf targets. This determines which `<name>Main` / `<name>Test`
    /// directories should be created.
    ///
    /// For example, given `["iosArm64", "macosArm64", "jvm"]`, returns
    /// `{"ios", "macos", "apple", "native", "common", "jvm"}` (unordered).
    pub fn intermediates_for(&self, source_set_names: &[&str]) -> Vec<&'static str> {
        let mut result = std::collections::HashSet::new();
        for name in source_set_names {
            // The leaf itself (already added by caller as a target source set)
            for ancestor in self.ancestors_of(name) {
                result.insert(ancestor);
            }
        }
        let mut sorted: Vec<&str> = result.into_iter().collect();
        sorted.sort();
        sorted
    }
}
