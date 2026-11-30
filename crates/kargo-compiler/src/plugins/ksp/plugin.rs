//! Running KSP1 as a `kotlinc` compiler plugin.
//!
//! KSP1 has no standalone entry point: it runs inside a compilation, which is
//! why this produces arguments rather than running anything. The compilation
//! those arguments drive exists only to make the processors run -- its class
//! output is thrown away.

use std::collections::BTreeMap;

use super::super::ApContext;
use super::{declared_processor_jars, extend_unique, KspPaths, KspToolchain, KSP_PLUGIN_ID};
use crate::classpath::to_classpath_string;

/// Build KSP1 compiler arguments for a KSP-only pass with `kotlinc`.
///
/// Empty when there is nothing to run: a KSP2 toolchain, or no processor that
/// has been fetched. The caller takes that as "no pass".
pub fn build_ksp1_args(ksp: &KspToolchain, ap: &ApContext<'_>, options: &BTreeMap<String, String>) -> Vec<String> {
    let KspToolchain::Ksp1 { cmdline_jar, api_jar } = ksp else {
        return Vec::new();
    };

    let processor_jars = declared_processor_jars(ap.processors, ap.cache);
    if processor_jars.is_empty() {
        return Vec::new();
    }

    let paths = KspPaths::new(ap.generated_dir);
    for dir in paths.generated().into_iter().chain([&paths.caches]) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            tracing::warn!("Failed to create KSP output directory {}: {e}", dir.display());
        }
    }

    let loading = extend_unique(processor_jars, ap.processor_scope_jars.iter());

    let mut args = vec![
        format!("-Xplugin={}", cmdline_jar.to_string_lossy()),
        format!("-Xplugin={}", api_jar.to_string_lossy()),
        // The pass compiles sources only so the processors see them; a source
        // set that is entirely generated has none of its own yet.
        "-Xallow-no-source-files".to_string(),
        plugin_option("apclasspath", &to_classpath_string(&loading)),
        plugin_option("projectBaseDir", &ap.project_dir.to_string_lossy()),
        plugin_option("kotlinOutputDir", &paths.kotlin.to_string_lossy()),
        plugin_option("javaOutputDir", &paths.java.to_string_lossy()),
        plugin_option("classOutputDir", &paths.classes.to_string_lossy()),
        plugin_option("resourceOutputDir", &paths.resources.to_string_lossy()),
        plugin_option("kspOutputDir", &paths.root.to_string_lossy()),
        plugin_option("cachesDir", &paths.caches.to_string_lossy()),
        // KSP1's incremental mode tracks state this pass does not keep: every
        // pass is a full pass.
        plugin_option("incremental", "false"),
    ];

    args.extend(
        options
            .iter()
            .map(|(key, value)| plugin_option("apoption", &format!("{key}={value}"))),
    );
    args
}

/// One `-P=plugin:<id>:<key>=<value>`, which is how `kotlinc` passes anything
/// to a compiler plugin.
fn plugin_option(key: &str, value: &str) -> String {
    format!("-P=plugin:{KSP_PLUGIN_ID}:{key}={value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_option_carries_the_ksp_plugin_id() {
        assert_eq!(
            plugin_option("incremental", "false"),
            "-P=plugin:com.google.devtools.ksp.symbol-processing:incremental=false",
            "kotlinc routes the option by this id, so a wrong one is silently ignored"
        );
    }
}
