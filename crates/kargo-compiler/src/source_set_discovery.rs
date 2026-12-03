//! Discover Kotlin source sets from the project layout on disk.
//!
//! Supports two layout conventions:
//! - **JVM-only**: `src/main/kotlin/`, `src/test/kotlin/`
//! - **KMP (multiplatform)**: `src/commonMain/kotlin/`, `src/jvmMain/kotlin/`, etc.
//!
//! The KMP layout includes the intermediate sets the target list implies —
//! `appleMain` for two Apple targets, `iosMain` for two iOS ones — so shared
//! code is written once. [`DiscoveredSources::main_chain`] then narrows them to
//! the one target being built.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use kargo_core::manifest::Manifest;
use kargo_core::source_set::SourceSet;
use kargo_core::target::KotlinTarget;

use crate::source_set_hierarchy::SourceSetHierarchy;

/// Collected source sets for a project, split into main and test groups.
#[derive(Debug)]
pub struct DiscoveredSources {
    /// The source sets that compile into the main output.
    pub main_sources: Vec<SourceSet>,
    /// The source sets that compile into the test output.
    pub test_sources: Vec<SourceSet>,
}

impl DiscoveredSources {
    /// The main source sets `target` compiles, from `commonMain` down to the
    /// target's own set.
    ///
    /// Two things ride on the order and on what it leaves out: a build for one
    /// target must not compile another's code, and resources are staged in
    /// this order, so the most specific set is copied last and wins a name
    /// collision.
    pub fn main_chain(&self, target: KotlinTarget) -> Vec<&SourceSet> {
        chain(&self.main_sources, target, "Main", "main")
    }

    /// The test source sets `target` compiles, in the same order.
    pub fn test_chain(&self, target: KotlinTarget) -> Vec<&SourceSet> {
        chain(&self.test_sources, target, "Test", "test")
    }
}

fn chain<'a>(sources: &'a [SourceSet], target: KotlinTarget, suffix: &str, maven: &str) -> Vec<&'a SourceSet> {
    let by_name = |name: &str| sources.iter().find(|ss| ss.name == name);
    let hierarchy = SourceSetHierarchy::standard();

    // The Maven layout's one set serves whichever target is built, so it
    // belongs to every chain.
    by_name(maven)
        .into_iter()
        .chain(
            hierarchy
                .chain_of(target.source_set_name())
                .into_iter()
                .filter_map(|name| by_name(&format!("{name}{suffix}"))),
        )
        .collect()
}

/// Discover source sets based on the project manifest and directory structure.
///
/// When only a single JVM target is defined and no `commonMain` exists,
/// the simpler `src/main/kotlin` layout is used. Otherwise, the KMP
/// multiplatform layout (`src/commonMain/kotlin`, `src/<target>Main/kotlin`)
/// is assumed.
pub fn discover(project_root: &Path, manifest: &Manifest) -> DiscoveredSources {
    let src = project_root.join("src");
    let is_multiplatform = manifest.targets.len() > 1 || src.join("commonMain").is_dir();

    if is_multiplatform {
        discover_kmp(&src, manifest)
    } else {
        discover_single_target(&src)
    }
}

fn discover_single_target(src: &Path) -> DiscoveredSources {
    let main = SourceSet::new("main", src.to_path_buf());
    let test = SourceSet::new("test", src.to_path_buf()).with_depends_on("main");

    DiscoveredSources {
        main_sources: vec![main],
        test_sources: vec![test],
    }
}

// Every name is added at most once: an intermediate like `apple` is shared by
// several leaf targets, and each leaf asks for the ones it sits under.
struct Kmp<'a> {
    src: &'a Path,
    hierarchy: SourceSetHierarchy,
    main: Vec<SourceSet>,
    test: Vec<SourceSet>,
    added_main: HashSet<String>,
    added_test: HashSet<String>,
}

impl<'a> Kmp<'a> {
    // `commonMain` and `commonTest` come whether or not their directories
    // exist: they are the root every other set's chain ends at.
    fn new(src: &'a Path) -> Self {
        Self {
            src,
            hierarchy: SourceSetHierarchy::standard(),
            main: vec![SourceSet::new("commonMain", src.to_path_buf())],
            test: vec![SourceSet::new("commonTest", src.to_path_buf()).with_depends_on("commonMain")],
            added_main: HashSet::from(["common".to_string()]),
            added_test: HashSet::from(["common".to_string()]),
        }
    }

    // Adds `<name>Main` and `<name>Test` if the project created them. A test
    // set depends on its parent's test set and on its own main set, which is
    // what lets a test see the target's declarations as well as the shared ones.
    fn add(&mut self, name: &str) {
        if self.on_disk(name, "Main") && self.added_main.insert(name.to_string()) {
            let parent = nearest(self.hierarchy.ancestors_of(name), &self.added_main);
            self.main.push(
                SourceSet::new(format!("{name}Main"), self.src.to_path_buf()).with_depends_on(format!("{parent}Main")),
            );
        }

        if self.on_disk(name, "Test") && self.added_test.insert(name.to_string()) {
            let parent = nearest(self.hierarchy.ancestors_of(name), &self.added_test);
            let own_main = nearest(self.hierarchy.chain_of(name).into_iter().rev(), &self.added_main);
            self.test.push(
                SourceSet::new(format!("{name}Test"), self.src.to_path_buf())
                    .with_depends_on(format!("{parent}Test"))
                    .with_depends_on(format!("{own_main}Main")),
            );
        }
    }

    // One `iosMain` is enough for two iOS targets, so a set the project never
    // created is not a set: naming it would point `depends_on` at nothing.
    fn on_disk(&self, name: &str, suffix: &str) -> bool {
        self.src.join(format!("{name}{suffix}")).is_dir()
    }

    fn finish(self) -> DiscoveredSources {
        DiscoveredSources {
            main_sources: self.main,
            test_sources: self.test,
        }
    }
}

// The first of `candidates` the project created, so a gap in the middle of the
// chain is skipped rather than depended on.
fn nearest<'a>(candidates: impl IntoIterator<Item = &'a str>, added: &HashSet<String>) -> String {
    candidates
        .into_iter()
        .find(|candidate| added.contains(*candidate))
        .unwrap_or("common")
        .to_string()
}

fn discover_kmp(src: &Path, manifest: &Manifest) -> DiscoveredSources {
    let mut kmp = Kmp::new(src);

    let leaves: Vec<&str> = manifest
        .targets
        .keys()
        .filter_map(|key| KotlinTarget::parse(key).map(|target| target.source_set_name()))
        .collect();

    // Intermediates first, parent before child: a set declares a dependency on
    // the nearest one above it that exists, so everything above it has to have
    // been considered by the time it is added.
    let intermediates = kmp.hierarchy.intermediates_for(&leaves);
    for intermediate in intermediates {
        if intermediate != "common" {
            kmp.add(intermediate);
        }
    }

    for leaf in leaves {
        kmp.add(leaf);
    }

    kmp.finish()
}

/// Recursively collect all `.kt` files from the given directories.
pub fn collect_kotlin_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        if dir.is_dir() {
            collect_files_recursive(dir, &mut files);
        }
    }
    files.sort();
    files
}

/// Public recursive file collector used by other modules.
pub fn collect_files_recursive_pub(dir: &Path, out: &mut Vec<PathBuf>) {
    collect_files_recursive(dir, out);
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    kargo_util::fs::walk_files(dir, &mut |entry| {
        let name = entry.file_name();
        if Path::new(&name)
            .extension()
            .is_some_and(|ext| ext == "kt" || ext == "java")
        {
            out.push(entry.path());
        }
    });
}
