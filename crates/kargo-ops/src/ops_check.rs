//! Operation: type-check without producing output artifacts.
//!
//! Runs the compiler in check-only mode to validate sources and report
//! diagnostics without writing .class files to the build directory.

use std::path::Path;

use kargo_compiler::dispatch::CompilerDispatch;
use kargo_compiler::source_set_discovery::collect_kotlin_files;
use kargo_compiler::unit::{CompilationOutput, CompilationUnit, Diagnostic, DiagnosticSeverity};
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::ops_setup;

/// Render one diagnostic in the `file:line: severity: message` shape editors
/// parse. A diagnostic missing a line keeps the file, and one missing both
/// keeps neither rather than printing an empty location.
pub fn format_diagnostic(diagnostic: &Diagnostic) -> String {
    let severity = match diagnostic.severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
        DiagnosticSeverity::Info => "info",
    };
    let location = match (&diagnostic.file, diagnostic.line) {
        (Some(file), Some(line)) => format!("{file}:{line}: "),
        (Some(file), None) => format!("{file}: "),
        _ => String::new(),
    };
    format!("{location}{severity}: {}", diagnostic.message)
}

/// Print the diagnostics and turn the compiler's verdict into the command's.
///
/// Diagnostics are printed either way: a warning on a successful check is
/// still worth seeing.
pub fn report(output: &CompilationOutput) -> miette::Result<()> {
    for diagnostic in &output.diagnostics {
        ui::diagnostic(&format_diagnostic(diagnostic));
    }

    if output.success {
        ui::status("Finished", "check passed");
        Ok(())
    } else {
        Err(KargoError::Compilation {
            message: "type-check failed".into(),
        }
        .into())
    }
}

/// Type-check the project without producing output artifacts.
pub async fn check(project_dir: &Path, verbose: bool) -> miette::Result<()> {
    let ctx = crate::BuildContext::load(project_dir, None, None, false).await?;

    if verbose {
        ops_setup::print_preflight_summary(&ctx.preflight);
        ui::blank();
    }

    ui::status(
        "Checking",
        &format!(
            "{} v{}",
            ctx.manifest.package.name, ctx.manifest.package.version
        ),
    );

    let mut all_kotlin_dirs: Vec<std::path::PathBuf> = Vec::new();
    for ss in &ctx.discovered.main_sources {
        all_kotlin_dirs.extend(ss.kotlin_dirs.clone());
    }
    let main_sources = collect_kotlin_files(&all_kotlin_dirs);

    if main_sources.is_empty() {
        ui::status_warn("Warning", "no Kotlin source files to check");
        return Ok(());
    }

    let unit = CompilationUnit {
        name: "check".into(),
        target: ctx.target,
        sources: main_sources,
        resource_dirs: vec![],
        classpath: ctx.classpath.compile_jars,
        output_dir: ctx.build_dir.join("check-output"),
        compiler_args: ctx.profile.compiler_args.clone(),
        is_test: false,
        generated_sources: vec![],
        processor_jars: vec![],
    };

    let compiler = CompilerDispatch::resolve(
        ctx.target,
        ctx.preflight.toolchain.clone(),
        ctx.preflight.jdk.home.clone(),
        ctx.preflight.java_target.clone(),
    );

    let output = compiler.check_only(&unit, &ctx.env)?;

    report(&output)
}
