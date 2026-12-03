//! Shared fixtures for the kargo-compiler integration tests.
//!
//! Every target that builds a `CompilationUnit` needs the same scaffolding, so
//! it lives here rather than being copied per file.
//!
//! Every target links its own copy of this module and uses a subset of it, so
//! the unused parts are not dead code in any meaningful sense.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use kargo_compiler::plugins::{ApContext, ProcessorInfo};
use kargo_compiler::unit::CompilationUnit;
use kargo_core::target::KotlinTarget;
use kargo_maven::cache::LocalCache;

/// Write `content` to `path`, creating the parent directories.
pub fn write(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
    }
    std::fs::write(path, content).expect("the temp file is writable");
}

/// A minimal JVM unit with no sources, for callers that fill in what they need.
pub fn unit(name: &str, output_dir: PathBuf) -> CompilationUnit {
    CompilationUnit {
        name: name.to_string(),
        target: KotlinTarget::Jvm,
        sources: vec![],
        resource_dirs: vec![],
        classpath: vec![],
        output_dir,
        java_target: "21".to_string(),
        compiler_args: vec![],
        is_test: false,
        generated_sources: vec![],
        processor_jars: vec![],
    }
}

/// A unit with one source file on disk and a non-empty output directory, which
/// is the state `incremental::check` treats as "already built once".
pub struct BuiltUnit {
    pub _tmp: tempfile::TempDir,
    pub project: PathBuf,
    pub fp_dir: PathBuf,
    pub source: PathBuf,
    pub unit: CompilationUnit,
}

impl BuiltUnit {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path().to_path_buf();

        let source = project.join("src").join("Main.kt");
        write(&source, "fun main() {}");

        let output_dir = project.join("build").join("classes");
        write(&output_dir.join("MainKt.class"), "fake class file");

        let fp_dir = project.join(".kargo").join("fingerprints");

        let mut unit = unit("main", output_dir);
        unit.sources = vec![source.clone()];

        Self {
            _tmp: tmp,
            project,
            fp_dir,
            source,
            unit,
        }
    }
}

/// A project an [`ApContext`] can be described over, with nothing on disk.
///
/// An annotation-processing pass takes the whole context, so a caller that
/// cares about two of its fields still has to name the other eight. This names
/// them, pointing every path at one temporary directory.
pub struct ApProject {
    pub root: PathBuf,
    pub generated: PathBuf,
    pub cache: LocalCache,
    pub scope_jars: Vec<PathBuf>,
}

impl ApProject {
    /// The cache is passed in rather than derived: a target that seeds one
    /// decides where its root is, and guessing differently here would leave
    /// the pass finding no processor and the test asserting nothing.
    pub fn new(root: &Path, cache: LocalCache) -> Self {
        Self {
            root: root.to_path_buf(),
            generated: root.join("generated"),
            cache,
            scope_jars: Vec::new(),
        }
    }

    /// The JARs of this pass's own scope, which decide the processors it runs.
    pub fn with_scope_jars(mut self, jars: &[PathBuf]) -> Self {
        self.scope_jars = jars.to_vec();
        self
    }

    pub fn ap<'a>(&'a self, processors: &'a [ProcessorInfo]) -> ApContext<'a> {
        ApContext {
            processors,
            cache: &self.cache,
            sources: &[],
            library_jars: &[],
            processor_scope_jars: &self.scope_jars,
            all_processor_jars: &[],
            kotlin_home: &self.root,
            jdk_home: &self.root,
            project_dir: &self.root,
            generated_dir: &self.generated,
        }
    }
}
