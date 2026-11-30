//! KSP (Kotlin Symbol Processing): provisioning the toolchain and running it.
//!
//! KSP comes in two incompatible shapes and the version decides which, which
//! is why there is a module per shape. KSP1 is a `kotlinc` compiler plugin, so
//! `plugin` produces arguments; KSP2 from 2.3 on is a separate program, so
//! `standalone` runs one. `provision` fetches whichever the version calls for.

use std::path::{Path, PathBuf};

use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;

use super::{ProcessorInfo, ProcessorKind};

const KSP_GROUP: &str = "com.google.devtools.ksp";
const KSP_API_ARTIFACT: &str = "symbol-processing-api";
const KSP_CMDLINE_ARTIFACT: &str = "symbol-processing-cmdline";
const KSP_AA_ARTIFACT: &str = "symbol-processing-aa";
const KSP_COMMON_DEPS_ARTIFACT: &str = "symbol-processing-common-deps";

const INTELLIJ_COROUTINES_GROUP: &str = "org.jetbrains.intellij.deps.kotlinx";
const INTELLIJ_COROUTINES_ARTIFACT: &str = "kotlinx-coroutines-core-jvm";

/// Default IntelliJ coroutines version when POM lookup fails.
const INTELLIJ_COROUTINES_DEFAULT_VERSION: &str = "1.8.0-intellij-14";

const KSP_PLUGIN_ID: &str = "com.google.devtools.ksp.symbol-processing";

mod plugin;
mod provision;
mod standalone;

pub use plugin::build_ksp1_args;
pub use provision::ensure_ksp_toolchain;
use provision::extract_pom_dep_version;
pub use standalone::{run_ksp2_standalone, Invocation as KspInvocation};

/// Resolved KSP tooling JARs ready for invocation.
#[derive(Debug)]
#[expect(
    clippy::module_name_repetitions,
    reason = "`plugins` re-exports `kapt` and `ksp` with a glob, so these names share one \
              namespace with each other and with `plugins`' own processor types: `plugins::Paths` and \
              `plugins::Toolchain` would not say which processor they belong to. Dropping those two \
              globs is what would make the module path carry the word, and is its own change."
)]
pub enum KspToolchain {
    /// KSP1: compiler plugin JARs used with `-Xplugin` in `kotlinc`.
    Ksp1 {
        /// The plugin itself, which `kotlinc` loads.
        cmdline_jar: PathBuf,
        /// The API processors are written against, needed on the same plugin
        /// classpath.
        api_jar: PathBuf,
    },
    /// KSP2: standalone JARs invoked via `java -cp ... KSPJvmMain`.
    Ksp2 {
        /// The analysis-API implementation, which is what reads the sources.
        aa_jar: PathBuf,
        /// The API processors are written against.
        api_jar: PathBuf,
        /// Dependencies the other two share.
        common_deps_jar: PathBuf,
        /// The IntelliJ coroutines build KSP2 needs at run time, whose
        /// version comes from the release's own POM.
        coroutines_jar: PathBuf,
    },
}

/// Returns `true` if the KSP version uses the KSP2 standalone format (>= 2.3.0).
///
/// KSP1 versions contain a `-` separator (e.g. `2.2.21-2.0.5` = kotlinVer-kspVer).
/// KSP2 versions are standalone (e.g. `2.3.0`, `2.3.6`).
pub fn is_ksp2(version: &str) -> bool {
    if version.contains('-') {
        return false;
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() >= 2 {
        let major: u32 = parts[0].parse().unwrap_or(0);
        let minor: u32 = parts[1].parse().unwrap_or(0);
        return major > 2 || (major == 2 && minor >= 3);
    }
    false
}

/// Determine the KSP version to use.
///
/// Priority: explicit `ksp-version` in `[package]` > derived from Kotlin version.
pub fn resolve_ksp_version(manifest: &Manifest) -> String {
    if let Some(ref v) = manifest.package.ksp_version {
        return v.clone();
    }
    manifest.package.kotlin.clone()
}

/// Return `(group, artifact, version)` tuples for all KSP toolchain JARs that
/// are auto-provisioned into the project cache but not tracked by the resolver.
///
/// Call this with the manifest's `ksp-version` to protect these entries from
/// being pruned by `cache.prune()`.
pub fn auto_provisioned_ksp_jars(ksp_version: &str, cache: &LocalCache) -> Vec<(String, String, String)> {
    let mut coords = Vec::new();
    if ksp_version.is_empty() {
        return coords;
    }

    if is_ksp2(ksp_version) {
        coords.push((KSP_GROUP.into(), KSP_AA_ARTIFACT.into(), ksp_version.into()));
        coords.push((KSP_GROUP.into(), KSP_API_ARTIFACT.into(), ksp_version.into()));
        coords.push((KSP_GROUP.into(), KSP_COMMON_DEPS_ARTIFACT.into(), ksp_version.into()));

        let pom_path = cache.artifact_dir(KSP_GROUP, KSP_AA_ARTIFACT, ksp_version);
        let pom_file = pom_path.join(format!("{KSP_AA_ARTIFACT}-{ksp_version}.pom"));
        let coroutines_ver = std::fs::read_to_string(&pom_file)
            .ok()
            .and_then(|content| {
                extract_pom_dep_version(&content, INTELLIJ_COROUTINES_GROUP, INTELLIJ_COROUTINES_ARTIFACT)
            })
            .unwrap_or_else(|| INTELLIJ_COROUTINES_DEFAULT_VERSION.to_string());

        coords.push((
            INTELLIJ_COROUTINES_GROUP.into(),
            INTELLIJ_COROUTINES_ARTIFACT.into(),
            coroutines_ver,
        ));
    } else {
        coords.push((KSP_GROUP.into(), KSP_CMDLINE_ARTIFACT.into(), ksp_version.into()));
        coords.push((KSP_GROUP.into(), KSP_API_ARTIFACT.into(), ksp_version.into()));
    }

    coords
}

/// Quick check if a source file imports code generated by annotation processors
/// (KSP or KAPT). KSP1 runs the full Kotlin frontend over the sources it
/// processes, so a file importing a symbol that processing has yet to generate
/// fails to resolve; those files sit out the KSP1 pass.
pub fn references_generated_imports(path: &Path) -> bool {
    if let Ok(content) = std::fs::read_to_string(path) {
        for line in content.lines().take(40) {
            let trimmed = line.trim();
            if !trimmed.starts_with("import ") {
                continue;
            }
            if trimmed.contains(".ksp.generated") {
                return true;
            }
            if trimmed.contains(".generated.") {
                return true;
            }
            if let Some(class_name) = trimmed.trim_end_matches(';').rsplit('.').next() {
                if class_name.starts_with("Dagger") {
                    return true;
                }
            }
        }
    }
    false
}

/// Where a KSP pass writes, under `generated/ksp`.
///
/// KSP2 is told each of these separately and KSP1 takes them as plugin
/// options, so both passes derive them the same way rather than each
/// rebuilding the paths.
pub(super) struct KspPaths {
    pub(super) root: PathBuf,
    pub(super) kotlin: PathBuf,
    pub(super) java: PathBuf,
    pub(super) classes: PathBuf,
    pub(super) resources: PathBuf,
    /// KSP2's incremental state. Survives a run's output being cleared,
    /// which is what lets it track input-to-output mappings.
    pub(super) caches: PathBuf,
}

impl KspPaths {
    pub(super) fn new(generated_dir: &Path) -> Self {
        let root = generated_dir.join("ksp");
        Self {
            kotlin: root.join("kotlin"),
            java: root.join("java"),
            classes: root.join("classes"),
            resources: root.join("resources"),
            caches: root.join("caches"),
            root,
        }
    }

    /// The directories a run generates into, which every run starts empty.
    ///
    /// An aggregating processor writes one file from many inputs, so output
    /// left by a previous run can collide with what this one produces.
    pub(super) fn generated(&self) -> [&PathBuf; 4] {
        [&self.kotlin, &self.java, &self.classes, &self.resources]
    }

    /// Whether the last run left any Kotlin behind.
    pub(super) fn produced_kotlin(&self) -> bool {
        self.kotlin.is_dir()
            && std::fs::read_dir(&self.kotlin)
                .map(|entries| entries.flatten().next().is_some())
                .unwrap_or(false)
    }
}

/// The cached jars of the KSP processors a project declares.
///
/// Empty when no KSP processor is declared, or when none of them has been
/// fetched -- both of which mean there is no pass to run.
pub(super) fn declared_processor_jars(processors: &[ProcessorInfo], cache: &LocalCache) -> Vec<PathBuf> {
    processors
        .iter()
        .filter(|p| p.kind == ProcessorKind::Ksp)
        .filter_map(|p| cache.get_jar(&p.group, &p.artifact, &p.version, None))
        .collect()
}

/// Append the jars not already present, preserving order.
pub(super) fn extend_unique<'a>(mut jars: Vec<PathBuf>, extra: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    for jar in extra {
        if !jars.contains(jar) {
            jars.push(jar.clone());
        }
    }
    jars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processor(kind: ProcessorKind, artifact: &str) -> ProcessorInfo {
        ProcessorInfo {
            name: artifact.to_string(),
            group: "com.example".to_string(),
            artifact: artifact.to_string(),
            version: "1.0.0".to_string(),
            kind,
        }
    }

    /// A cache holding a placeholder JAR for each given processor.
    fn cache_holding(root: &Path, processors: &[&ProcessorInfo]) -> LocalCache {
        let cache = LocalCache::new(root);
        for p in processors {
            cache
                .put_jar(&p.group, &p.artifact, &p.version, None, b"jar")
                .expect("the temp cache is writable");
        }
        cache
    }

    #[test]
    fn every_output_path_sits_under_one_ksp_directory() {
        let generated = PathBuf::from("build").join("generated");

        let paths = KspPaths::new(&generated);

        assert_eq!(
            paths.root,
            generated.join("ksp"),
            "the pass owns one directory, not five"
        );
        for dir in paths.generated().into_iter().chain([&paths.caches]) {
            assert_eq!(
                dir.parent(),
                Some(paths.root.as_path()),
                "{} has to sit under the pass's own root",
                dir.display()
            );
        }
    }

    #[test]
    fn the_caches_are_not_one_of_the_generated_directories() {
        let paths = KspPaths::new(Path::new("generated"));

        assert!(
            !paths.generated().contains(&&paths.caches),
            "clearing the caches with the output would make every incremental pass a full one"
        );
    }

    #[test]
    fn kotlin_counts_as_produced_only_once_a_file_lands_in_it() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let paths = KspPaths::new(tmp.path());

        assert!(!paths.produced_kotlin(), "a pass that never ran generated nothing");

        std::fs::create_dir_all(&paths.kotlin).expect("the temp dir is writable");
        assert!(
            !paths.produced_kotlin(),
            "the directory is created before the pass runs, so its existence proves nothing"
        );

        std::fs::write(paths.kotlin.join("Generated.kt"), "class Generated").expect("the temp dir is writable");
        assert!(
            paths.produced_kotlin(),
            "one generated file is what makes a second compilation worth running"
        );
    }

    #[test]
    fn only_cached_ksp_processors_are_declared() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cached = processor(ProcessorKind::Ksp, "cached-ksp");
        let kapt = processor(ProcessorKind::Kapt, "cached-kapt");
        let processors = vec![
            cached.clone(),
            processor(ProcessorKind::Ksp, "never-fetched"),
            kapt.clone(),
        ];
        let cache = cache_holding(tmp.path(), &[&cached, &kapt]);

        let jars = declared_processor_jars(&processors, &cache);

        assert_eq!(
            jars.len(),
            1,
            "a KAPT processor and an unfetched one both contribute nothing: {jars:?}"
        );
        assert!(
            jars[0].ends_with("cached-ksp-1.0.0.jar"),
            "the one jar is the cached KSP processor: {jars:?}"
        );
    }

    #[test]
    fn extending_keeps_the_first_position_of_a_repeated_jar() {
        let first = PathBuf::from("a.jar");
        let second = PathBuf::from("b.jar");
        let third = PathBuf::from("c.jar");

        let jars = extend_unique(vec![first.clone(), second.clone()], [&third, &first].into_iter());

        assert_eq!(
            jars,
            vec![first, second, third],
            "a jar already on the classpath must not be added a second time"
        );
    }
}
