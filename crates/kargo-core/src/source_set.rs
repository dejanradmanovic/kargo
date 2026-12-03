//! Source sets: their directories and the `depends_on` chain that links them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Represents a Kotlin source set (e.g., commonMain, jvmMain, freeMain).
#[derive(Debug, Clone)]
pub struct SourceSet {
    /// The set's name, which is also its directory under `src/` and the
    /// prefix a `depends_on` entry refers to.
    pub name: String,
    /// The directories compiled as part of this set. More than one only when
    /// a manifest adds to the conventional `src/<name>/kotlin`.
    pub kotlin_dirs: Vec<PathBuf>,
    /// The directories packaged as resources.
    pub resource_dirs: Vec<PathBuf>,
    /// The sets this one sees the declarations of, by name. Sorted, so the
    /// compiler arguments it produces do not change between runs.
    pub depends_on: BTreeSet<String>,
}

/// An explicit `[source-sets.<name>]` declaration, which replaces what the
/// conventions would otherwise infer for that set.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Override {
    /// Source roots, relative to the project root.
    #[serde(default)]
    pub kotlin: Vec<PathBuf>,
    /// Resource roots, relative to the project root.
    #[serde(default)]
    pub resources: Vec<PathBuf>,
    /// The sets this one sees, in place of the inferred parent.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// The targets this set compiles into, which is how a grouping the
    /// standard hierarchy does not provide gets one.
    #[serde(default)]
    pub targets: Vec<String>,
}

impl SourceSet {
    /// Create a new source set with conventional directory paths under `base_dir`.
    pub fn new(name: impl Into<String>, base_dir: PathBuf) -> Self {
        let name = name.into();
        let kotlin_dir = base_dir.join(&name).join("kotlin");
        let resource_dir = base_dir.join(&name).join("resources");
        Self {
            name,
            kotlin_dirs: vec![kotlin_dir],
            resource_dirs: vec![resource_dir],
            depends_on: BTreeSet::new(),
        }
    }

    /// Add a dependency on another source set (builder pattern).
    pub fn with_depends_on(mut self, parent: impl Into<String>) -> Self {
        self.depends_on.insert(parent.into());
        self
    }

    /// Replace the conventional directories and parents with the ones
    /// `declared` names, resolving its paths against `project_root`.
    pub fn apply(&mut self, declared: &Override, project_root: &Path) {
        if !declared.kotlin.is_empty() {
            self.kotlin_dirs = under(project_root, &declared.kotlin);
        }
        if !declared.resources.is_empty() {
            self.resource_dirs = under(project_root, &declared.resources);
        }
        if !declared.depends_on.is_empty() {
            self.depends_on = declared.depends_on.iter().cloned().collect();
        }
    }

    /// Returns `true` if any of the Kotlin source directories exist on disk.
    pub fn exists(&self) -> bool {
        self.kotlin_dirs.iter().any(|d| d.is_dir())
    }
}

fn under(root: &Path, dirs: &[PathBuf]) -> Vec<PathBuf> {
    dirs.iter().map(|dir| root.join(dir)).collect()
}
