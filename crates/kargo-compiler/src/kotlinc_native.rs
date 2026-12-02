//! Native Kotlin compiler (kotlinc-native) invocation and CInterop.
//!
//! Stub implementation that returns "not yet supported" errors.
//! Full implementation planned for Phase 5 (KMP).

use std::path::PathBuf;

use kargo_core::target::KotlinTarget;
use kargo_toolchain::discovery::ToolchainPaths;

use crate::dispatch::TargetCompiler;
use crate::env::BuildEnv;
use crate::unit::{CompilationOutput, CompilationUnit};

/// The Kotlin/Native backend. A placeholder: it names `kotlinc-native` but every compile and check
/// returns `NotImplemented`.
pub struct NativeCompiler {
    target: KotlinTarget,
}

impl NativeCompiler {
    /// Create a native backend for one target.
    pub fn new(target: KotlinTarget) -> Self {
        Self { target }
    }
}

impl TargetCompiler for NativeCompiler {
    fn compile(
        &self,
        _unit: &CompilationUnit,
        _sources: &[PathBuf],
        _env: &BuildEnv,
    ) -> miette::Result<CompilationOutput> {
        Err(kargo_util::errors::KargoError::NotImplemented {
            what: format!("Compilation for target {}", self.target),
            help: "JVM targets build today; Native support is planned for Phase 5 (KMP)".to_string(),
        }
        .into())
    }

    fn check_only(
        &self,
        _unit: &CompilationUnit,
        _sources: &[PathBuf],
        _env: &BuildEnv,
    ) -> miette::Result<CompilationOutput> {
        Err(kargo_util::errors::KargoError::NotImplemented {
            what: format!("Type-checking for target {}", self.target),
            help: "JVM targets type-check today; see https://dejanradmanovic.github.io/kargo/status.html".to_string(),
        }
        .into())
    }

    fn target(&self) -> KotlinTarget {
        self.target
    }

    fn compiler_binary(&self, toolchain: &ToolchainPaths) -> PathBuf {
        toolchain
            .kotlin_native
            .clone()
            .unwrap_or_else(|| kargo_toolchain::discovery::launcher(&toolchain.home, "kotlinc-native"))
    }
}
