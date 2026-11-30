//! `kargo check` diagnostic rendering and verdict.
//!
//! The compile itself needs a toolchain; formatting what came back does not.
//! The `file:line:` prefix is the part editors parse, so it is worth pinning.

use std::path::PathBuf;

use kargo_compiler::unit::{CompilationOutput, Diagnostic, DiagnosticSeverity};
use kargo_ops::ops_check::{format_diagnostic, report};

fn diagnostic(
    severity: DiagnosticSeverity,
    message: &str,
    file: Option<&str>,
    line: Option<u32>,
) -> Diagnostic {
    Diagnostic {
        severity,
        message: message.to_string(),
        file: file.map(str::to_string),
        line,
    }
}

fn output(success: bool, diagnostics: Vec<Diagnostic>) -> CompilationOutput {
    CompilationOutput {
        classes_dir: PathBuf::from("build/check-output"),
        success,
        diagnostics,
    }
}

#[test]
fn a_located_diagnostic_renders_file_line_severity_and_message() {
    let rendered = format_diagnostic(&diagnostic(
        DiagnosticSeverity::Error,
        "unresolved reference: foo",
        Some("src/Main.kt"),
        Some(7),
    ));

    assert_eq!(
        rendered, "src/Main.kt:7: error: unresolved reference: foo",
        "editors match on `file:line:`, so the separator and order are a contract"
    );
}

#[test]
fn every_severity_has_its_own_lowercase_label() {
    let cases = [
        (DiagnosticSeverity::Error, "error"),
        (DiagnosticSeverity::Warning, "warning"),
        (DiagnosticSeverity::Info, "info"),
    ];

    for (severity, label) in cases {
        let rendered = format_diagnostic(&diagnostic(severity, "m", Some("A.kt"), Some(1)));
        assert_eq!(
            rendered,
            format!("A.kt:1: {label}: m"),
            "{severity:?} should render as `{label}`"
        );
    }
}

#[test]
fn a_diagnostic_without_a_line_keeps_the_file() {
    let rendered = format_diagnostic(&diagnostic(
        DiagnosticSeverity::Warning,
        "deprecated API",
        Some("src/Legacy.kt"),
        None,
    ));

    assert_eq!(
        rendered, "src/Legacy.kt: warning: deprecated API",
        "a file-level diagnostic should still say which file"
    );
}

#[test]
fn a_diagnostic_without_a_file_has_no_location_prefix() {
    let rendered = format_diagnostic(&diagnostic(
        DiagnosticSeverity::Error,
        "could not find kotlin-stdlib",
        None,
        None,
    ));

    assert_eq!(
        rendered, "error: could not find kotlin-stdlib",
        "a toolchain-level error has no location, and must not print an empty one"
    );
}

#[test]
fn a_line_without_a_file_is_dropped_rather_than_printed_alone() {
    let rendered = format_diagnostic(&diagnostic(
        DiagnosticSeverity::Error,
        "orphaned",
        None,
        Some(42),
    ));

    assert_eq!(
        rendered, "error: orphaned",
        "a line number with no file would point nowhere"
    );
}

#[test]
fn a_successful_check_is_ok() {
    report(&output(true, vec![])).expect("a successful check with no diagnostics passes");
}

#[test]
fn warnings_do_not_fail_a_successful_check() {
    let out = output(
        true,
        vec![diagnostic(
            DiagnosticSeverity::Warning,
            "unused variable",
            Some("src/Main.kt"),
            Some(3),
        )],
    );

    report(&out).expect("a warning is reported but does not fail the check");
}

#[test]
fn a_failed_check_reports_a_compilation_error() {
    let out = output(
        false,
        vec![diagnostic(
            DiagnosticSeverity::Error,
            "type mismatch",
            Some("src/Main.kt"),
            Some(9),
        )],
    );

    let err = report(&out).expect_err("a failed check must not return Ok");
    assert!(
        err.to_string().contains("type-check failed"),
        "the error should say the check failed, got: {err}"
    );
}

#[test]
fn a_failed_check_with_no_diagnostics_still_fails() {
    let err = report(&output(false, vec![]))
        .expect_err("the verdict comes from `success`, not from the diagnostic count");
    assert!(err.to_string().contains("type-check failed"));
}
