//! Compilation unit: one compiler invocation with sources, classpath, and options.

use std::path::PathBuf;

use kargo_core::target::KotlinTarget;

/// A single compilation unit representing one `kotlinc` invocation.
#[derive(Debug, Clone)]
#[expect(
    clippy::module_name_repetitions,
    reason = "a compilation unit is the term of art, and both clippy-legal spellings are worse: \
              `unit::Unit` reads as Rust's unit type, and `unit::Compilation` names the act rather \
              than the thing the act is performed on."
)]
pub struct CompilationUnit {
    /// Human-readable name (e.g. "main", "test", "ksp").
    pub name: String,
    /// The Kotlin target this unit compiles for.
    pub target: KotlinTarget,
    /// Kotlin source files to compile.
    pub sources: Vec<PathBuf>,
    /// Resource directories to copy to the output.
    pub resource_dirs: Vec<PathBuf>,
    /// Dependency JAR files on the classpath.
    pub classpath: Vec<PathBuf>,
    /// Directory for compiled output (.class files, etc.).
    pub output_dir: PathBuf,
    /// The `-jvm-target` bytecode level.
    pub java_target: String,
    /// Extra compiler arguments from the profile or user config.
    pub compiler_args: Vec<String>,
    /// Whether this unit compiles test sources.
    pub is_test: bool,
    /// Directories containing generated sources (KSP/KAPT/BuildConfig).
    pub generated_sources: Vec<PathBuf>,
    /// Annotation processor JAR paths (KSP/KAPT), hashed into the fingerprint.
    pub processor_jars: Vec<PathBuf>,
}

impl CompilationUnit {
    /// Returns `true` if this unit has any sources to compile.
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty() || self.generated_sources.iter().any(|d| d.is_dir())
    }

    /// All source files: user sources + generated sources.
    pub fn all_sources(&self) -> Vec<PathBuf> {
        let mut all = self.sources.clone();
        for dir in &self.generated_sources {
            if dir.is_dir() {
                crate::source_set_discovery::collect_files_recursive_pub(dir, &mut all);
            }
        }
        all
    }
}

/// The result of compiling a single unit.
#[derive(Debug)]
pub struct CompilationOutput {
    /// Directory containing compiled artifacts.
    pub classes_dir: PathBuf,
    /// Whether compilation succeeded.
    pub success: bool,
    /// Compiler diagnostic messages (errors, warnings).
    pub diagnostics: Vec<Diagnostic>,
}

/// A single compiler diagnostic message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Diagnostic {
    /// Whether this stops the build.
    pub severity: DiagnosticSeverity,
    /// What the compiler said.
    pub message: String,
    /// The file it is about, absent for a diagnostic about the invocation
    /// rather than any source.
    pub file: Option<String>,
    /// The line within that file, which is what an editor jumps to.
    pub line: Option<u32>,
}

/// How much a [`Diagnostic`] matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    /// The compilation failed.
    Error,
    /// Compiled, but something is worth looking at.
    Warning,
    /// Informational only.
    Info,
}
