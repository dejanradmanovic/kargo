//! `kargo check` diagnostic rendering and verdict.
//!
//! The compile itself needs a toolchain; formatting what came back does not.
//! The `file:line:` prefix is the part editors parse, so it is worth pinning.

use std::path::PathBuf;
use std::time::Duration;

use kargo_compiler::unit::{CompilationOutput, Diagnostic, DiagnosticSeverity};
use kargo_core::target::KotlinTarget;
use kargo_ops::ops_check::{format_diagnostic, outcome_summary, report, Checked, Verdict};

fn diagnostic(severity: DiagnosticSeverity, message: &str, file: Option<&str>, line: Option<u32>) -> Diagnostic {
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

fn checked() -> Checked<'static> {
    Checked {
        sources: 3,
        target: KotlinTarget::Jvm,
        profile: "dev",
        elapsed: Duration::from_millis(1500),
        verdict: Verdict::Passed,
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
    let rendered = format_diagnostic(&diagnostic(DiagnosticSeverity::Error, "orphaned", None, Some(42)));

    assert_eq!(
        rendered, "error: orphaned",
        "a line number with no file would point nowhere"
    );
}

#[test]
fn a_successful_check_is_ok() {
    report(&output(true, vec![]), &checked()).expect("a successful check with no diagnostics passes");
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

    report(&out, &checked()).expect("a warning is reported but does not fail the check");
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

    let err = report(&out, &checked()).expect_err("a failed check must not return Ok");
    assert!(
        err.to_string().contains("type-check failed"),
        "the error should say the check failed, got: {err}"
    );
}

#[test]
fn a_failed_check_with_no_diagnostics_still_fails() {
    let err = report(&output(false, vec![]), &checked())
        .expect_err("the verdict comes from `success`, not from the diagnostic count");
    assert!(err.to_string().contains("type-check failed"));
}

#[test]
fn the_outcome_names_the_verdict_the_file_count_the_variant_and_the_time() {
    let summary = outcome_summary(&checked());

    assert_eq!(
        summary, "check passed: 3 source file(s) [jvm dev] in 1.50s",
        "the line is shaped like the build's so two runs can be compared, and it has to say \
         what was checked -- a project with more than one target has more than one answer"
    );
}

#[test]
fn the_outcome_reports_the_variant_it_was_given() {
    let summary = outcome_summary(&Checked {
        sources: 14,
        target: KotlinTarget::Js,
        profile: "release",
        elapsed: Duration::from_millis(8300),
        verdict: Verdict::Passed,
    });

    assert_eq!(summary, "check passed: 14 source file(s) [js release] in 8.30s");
}

/// kargo#198: `check` is the command run on every save, so a repeat run over
/// an unchanged tree reports from the marker instead of spending six seconds
/// in `kotlinc`. The line drops the file count because nothing was read --
/// claiming "3 source file(s)" for work that did not happen would be a lie
/// about what was verified.
#[test]
fn an_up_to_date_check_says_so_instead_of_counting_files_it_did_not_read() {
    let summary = outcome_summary(&Checked {
        verdict: Verdict::UpToDate,
        ..checked()
    });

    assert_eq!(
        summary, "check up-to-date [jvm dev] in 1.50s",
        "shaped like the build's `up-to-date` line, so the two commands read the same way"
    );
}

#[test]
fn the_up_to_date_line_still_names_the_variant_and_the_time() {
    let summary = outcome_summary(&Checked {
        sources: 14,
        target: KotlinTarget::Js,
        profile: "release",
        elapsed: Duration::from_millis(50),
        verdict: Verdict::UpToDate,
    });

    assert_eq!(
        summary, "check up-to-date [js release] in 0.05s",
        "a project with more than one target has more than one answer, skipped or not"
    );
}
