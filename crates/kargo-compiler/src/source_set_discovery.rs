//! Discover Kotlin source sets from the project layout on disk.
//!
//! Supports two layout conventions:
//! - **JVM-only**: `src/main/kotlin/`, `src/test/kotlin/`
//! - **KMP (multiplatform)**: `src/commonMain/kotlin/`, `src/jvmMain/kotlin/`, etc.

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

/// The KMP source-set tree as it is built up.
///
/// Every name is added at most once: an intermediate like `apple` is shared by
/// several leaf targets, and each leaf asks for the ones it sits under.
struct Kmp<'a> {
    src: &'a Path,
    hierarchy: SourceSetHierarchy,
    main: Vec<SourceSet>,
    test: Vec<SourceSet>,
    added_main: HashSet<String>,
    added_test: HashSet<String>,
}

impl<'a> Kmp<'a> {
    /// A tree holding only `commonMain` and `commonTest`, which every KMP
    /// project has whether or not its directories exist yet.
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

    /// Add `<name>Main` and `<name>Test`, each at most once.
    ///
    /// A test set depends on both its parent's test set and its own main set,
    /// which is what lets a test see the target's own declarations as well as
    /// the shared ones.
    fn add(&mut self, name: &str) {
        let parent = self.parent_of(name);

        if self.added_main.insert(name.to_string()) {
            self.main.push(
                SourceSet::new(format!("{name}Main"), self.src.to_path_buf()).with_depends_on(format!("{parent}Main")),
            );
        }
        if self.added_test.insert(name.to_string()) {
            self.test.push(
                SourceSet::new(format!("{name}Test"), self.src.to_path_buf())
                    .with_depends_on(format!("{parent}Test"))
                    .with_depends_on(format!("{name}Main")),
            );
        }
    }

    /// The name's parent in the standard hierarchy, or `common` at the top.
    fn parent_of(&self, name: &str) -> &'static str {
        self.hierarchy.ancestors_of(name).first().copied().unwrap_or("common")
    }

    fn finish(self) -> DiscoveredSources {
        DiscoveredSources {
            main_sources: self.main,
            test_sources: self.test,
        }
    }
}

fn discover_kmp(src: &Path, manifest: &Manifest) -> DiscoveredSources {
    let mut kmp = Kmp::new(src);

    let leaves: Vec<&str> = manifest
        .targets
        .keys()
        .filter_map(|key| KotlinTarget::parse(key).map(|target| target.source_set_name()))
        .collect();

    // Intermediates first: a leaf declares a dependency on the set above it,
    // so that set has to be in the tree by the time the leaf is added.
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
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "kt" || ext == "java") {
            out.push(path);
        }
    }
}
