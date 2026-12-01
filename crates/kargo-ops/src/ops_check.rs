//! Operation: type-check without producing output artifacts.
//!
//! Runs the compiler in check-only mode to validate sources and report
//! diagnostics without writing .class files to the build directory.
//!
//! The unit it checks is the build's: [`ops_build::prepare`] generates
//! `BuildConfig.kt` and runs the annotation processors first, and
//! [`ops_build::assemble_unit`] describes what the compiler is handed. A check
//! that assembled its own reported unresolved references to code the build
//! compiles (kargo#180).

use std::path::Path;
use std::time::{Duration, Instant};

use kargo_compiler::dispatch;
use kargo_compiler::unit::{CompilationOutput, CompilationUnit, Diagnostic, DiagnosticSeverity};
use kargo_core::target::KotlinTarget;
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::ops_build::{self, BuildOptions};
use crate::ops_setup;

/// What the closing line reports: how much was checked, what it was checked
/// for, and how long it took.
///
/// Shaped like the build's `Finished` line so a slow check leaves a number to
/// compare against the next one.
pub struct Checked<'a> {
    /// How many source files the compiler was handed.
    pub sources: usize,
    /// The target that was checked.
    pub target: KotlinTarget,
    /// The profile whose compiler arguments and generated sources were used.
    pub profile: &'a str,
    /// Wall time of the whole command.
    pub elapsed: Duration,
}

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

/// What the `Finished` line says: the verdict, how much was checked, for which
/// target and profile, and how long it took.
pub fn outcome_summary(checked: &Checked<'_>) -> String {
    format!(
        "check passed: {} source file(s) [{} {}] in {:.2}s",
        checked.sources,
        checked.target,
        checked.profile,
        checked.elapsed.as_secs_f64()
    )
}

/// Print the diagnostics and turn the compiler's verdict into the command's.
///
/// Diagnostics are printed either way: a warning on a successful check is
/// still worth seeing.
pub fn report(output: &CompilationOutput, checked: &Checked<'_>) -> miette::Result<()> {
    for diagnostic in &output.diagnostics {
        ui::diagnostic(&format_diagnostic(diagnostic));
    }

    if output.success {
        ui::status("Finished", &outcome_summary(checked));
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
    let start = Instant::now();
    let ctx = crate::BuildContext::load(project_dir, None, None, false).await?;

    if verbose {
        ops_setup::print_preflight_summary(&ctx.preflight);
        ui::blank();
    }

    ui::status(
        "Checking",
        &format!(
            "{} v{} ({} {})",
            ctx.manifest.package.name, ctx.manifest.package.version, ctx.target, ctx.profile_name
        ),
    );

    let opts = BuildOptions {
        verbose,
        ..BuildOptions::default()
    };
    let prepared = ops_build::prepare(&ctx, &opts).await?;
    if prepared.main_sources.is_empty() {
        ui::status_warn("Warning", "no Kotlin source files to check");
        return Ok(());
    }

    let phase = prepared.phase(&ctx, &opts);
    let unit = CompilationUnit {
        name: "check".into(),
        // The build's `output_dir` travels with the unit and is never written:
        // `check_only` compiles into a temporary directory it discards, which
        // is what makes this a check rather than a build.
        ..ops_build::assemble_unit(phase)
    };
    let output = type_check(phase, &unit)?;

    report(
        &output,
        &Checked {
            sources: unit.sources.len(),
            target: ctx.target,
            profile: &ctx.profile_name,
            elapsed: start.elapsed(),
        },
    )
}

/// Run the target's compiler in check-only mode, with a spinner while it works.
///
/// The type-check is the whole of this command's runtime and prints nothing
/// until it ends, so without the spinner a slow check is indistinguishable from
/// a hang. Shared with the build's phases rather than spun here, so that what
/// `--quiet` and a redirected stream do to a spinner is decided once.
fn type_check(phase: ops_build::Phase<'_>, unit: &CompilationUnit) -> miette::Result<CompilationOutput> {
    let ctx = phase.ctx;
    let compiler = dispatch::resolve(
        ctx.target,
        ctx.preflight.toolchain.clone(),
        ctx.preflight.jdk.home.clone(),
        ctx.preflight.java_target.clone(),
    );

    ops_build::progress::during(phase, &ops_build::progress_message("Type-checking", unit), || {
        compiler.check_only(unit, &ctx.env)
    })
}
