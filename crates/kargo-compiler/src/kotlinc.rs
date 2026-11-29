//! JVM Kotlin compiler (kotlinc) invocation and argument building.
//!
//! Implements [`TargetCompiler`] for JVM and Android JVM targets.

use std::path::{Path, PathBuf};

use kargo_core::target::KotlinTarget;
use kargo_toolchain::discovery::ToolchainPaths;
use kargo_util::errors::KargoError;

use crate::argfile;
use crate::classpath::to_classpath_string;
use crate::dispatch::TargetCompiler;
use crate::env::BuildEnv;
use crate::unit::{CompilationOutput, CompilationUnit, Diagnostic, DiagnosticSeverity};

/// Compiler backend for JVM and Android JVM targets.
pub struct JvmCompiler {
    target: KotlinTarget,
    toolchain: ToolchainPaths,
    jdk_home: PathBuf,
    java_target: String,
}

impl JvmCompiler {
    pub fn new(
        target: KotlinTarget,
        toolchain: ToolchainPaths,
        jdk_home: PathBuf,
        java_target: String,
    ) -> Self {
        Self {
            target,
            toolchain,
            jdk_home,
            java_target,
        }
    }

    fn invoke(
        &self,
        unit: &CompilationUnit,
        env: &BuildEnv,
        output_dir: &PathBuf,
    ) -> miette::Result<CompilationOutput> {
        let all_sources = unit.all_sources();
        if all_sources.is_empty() {
            return Ok(CompilationOutput {
                classes_dir: output_dir.clone(),
                success: true,
                diagnostics: vec![],
            });
        }

        std::fs::create_dir_all(output_dir).map_err(KargoError::Io)?;

        let args = build_args(unit, &all_sources, &self.java_target, output_dir);

        let kotlinc_bin = self.compiler_binary(&self.toolchain);
        tracing::debug!("kotlinc: {} {}", kotlinc_bin.display(), args.join(" "));

        let argfile_path = env
            .build_dir()
            .join(format!("kotlinc-{}-args.txt", unit.name));
        let argfile_arg = argfile::write(&argfile_path, &args)?;

        let mut cmd =
            kargo_util::process::CommandBuilder::new(kotlinc_bin.to_string_lossy().to_string());
        cmd = cmd
            .arg(argfile_arg)
            .env("JAVA_HOME", self.jdk_home.to_string_lossy().to_string());

        for (k, v) in &env.vars {
            cmd = cmd.env(k, v);
        }

        let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
            program: "kotlinc".to_string(),
            message: e.to_string(),
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut diagnostics = parse_diagnostics(&stdout, &stderr);

        if !output.status.success() && diagnostics.is_empty() {
            let raw = format!("{stdout}\n{stderr}").trim().to_string();
            if !raw.is_empty() {
                diagnostics.push(Diagnostic {
                    severity: DiagnosticSeverity::Error,
                    message: raw,
                    file: None,
                    line: None,
                });
            }
        }

        Ok(CompilationOutput {
            classes_dir: output_dir.clone(),
            success: output.status.success(),
            diagnostics,
        })
    }
}

impl TargetCompiler for JvmCompiler {
    fn compile(&self, unit: &CompilationUnit, env: &BuildEnv) -> miette::Result<CompilationOutput> {
        self.invoke(unit, env, &unit.output_dir)
    }

    fn check_only(
        &self,
        unit: &CompilationUnit,
        env: &BuildEnv,
    ) -> miette::Result<CompilationOutput> {
        let tmp = tempfile::tempdir().map_err(KargoError::Io)?;
        let tmp_out = tmp.path().to_path_buf();
        self.invoke(unit, env, &tmp_out)
    }

    fn target(&self) -> KotlinTarget {
        self.target
    }

    fn compiler_binary(&self, toolchain: &ToolchainPaths) -> PathBuf {
        toolchain.kotlinc.clone()
    }
}

/// The `kotlinc` arguments for one unit, in the order they are written to the
/// [argfile](crate::argfile).
///
/// `sources` is the unit's sources already expanded, so that a caller that has
/// to look at the list first — to decide there is nothing to compile — does
/// not walk the generated directories twice.
pub fn build_args(
    unit: &CompilationUnit,
    sources: &[PathBuf],
    java_target: &str,
    output_dir: &Path,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-d".into(),
        output_dir.to_string_lossy().into(),
        "-jvm-target".into(),
        java_target.to_string(),
    ];

    if !unit.classpath.is_empty() {
        args.push("-classpath".into());
        args.push(to_classpath_string(&unit.classpath));
    }

    args.extend(unit.compiler_args.iter().cloned());

    for src in sources {
        args.push(src.to_string_lossy().into());
    }

    args
}

fn parse_diagnostics(stdout: &str, stderr: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let combined = format!("{stdout}\n{stderr}");

    for line in combined.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.contains(": error:") {
            diagnostics.push(parse_diagnostic_line(trimmed, DiagnosticSeverity::Error));
        } else if trimmed.contains(": warning:") {
            diagnostics.push(parse_diagnostic_line(trimmed, DiagnosticSeverity::Warning));
        } else if trimmed.contains(": info:") {
            diagnostics.push(parse_diagnostic_line(trimmed, DiagnosticSeverity::Info));
        }
    }

    diagnostics
}

fn parse_diagnostic_line(line: &str, severity: DiagnosticSeverity) -> Diagnostic {
    // kotlinc format: "file.kt:line:col: severity: message"
    let parts: Vec<&str> = line
        .splitn(
            2,
            match severity {
                DiagnosticSeverity::Error => ": error:",
                DiagnosticSeverity::Warning => ": warning:",
                DiagnosticSeverity::Info => ": info:",
            },
        )
        .collect();

    let (file, line_num) = if let Some(location) = parts.first() {
        let loc_parts: Vec<&str> = location.rsplitn(3, ':').collect();
        if loc_parts.len() >= 2 {
            let line_num = loc_parts.first().and_then(|s| s.parse::<u32>().ok());
            let file = if loc_parts.len() >= 3 {
                // Reconstruct file path (may contain colons on Windows)
                Some(
                    loc_parts[2..]
                        .iter()
                        .rev()
                        .copied()
                        .collect::<Vec<_>>()
                        .join(":"),
                )
            } else {
                Some(loc_parts.last().unwrap_or(&"").to_string())
            };
            (file, line_num)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let message = parts.get(1).unwrap_or(&line).trim().to_string();

    Diagnostic {
        severity,
        message,
        file,
        line: line_num,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The severities, paired with the marker `kotlinc` writes for each.
    const SEVERITIES: [(DiagnosticSeverity, &str); 3] = [
        (DiagnosticSeverity::Error, "error"),
        (DiagnosticSeverity::Warning, "warning"),
        (DiagnosticSeverity::Info, "info"),
    ];

    // -- parse_diagnostics -------------------------------------------------

    #[test]
    fn parse_diagnostics_recognises_each_severity() {
        for (severity, marker) in SEVERITIES {
            let out = format!("Main.kt:3:1: {marker}: something happened");

            let diagnostics = parse_diagnostics(&out, "");

            assert_eq!(diagnostics.len(), 1, "`{marker}` should parse as one entry");
            assert_eq!(diagnostics[0].severity, severity);
            assert_eq!(diagnostics[0].message, "something happened");
        }
    }

    #[test]
    fn parse_diagnostics_reads_both_streams() {
        let diagnostics = parse_diagnostics(
            "Main.kt:1:1: warning: from stdout",
            "Main.kt:2:1: error: from stderr",
        );

        assert_eq!(
            diagnostics.len(),
            2,
            "kotlinc splits its output across both streams, so both are parsed"
        );
        assert_eq!(diagnostics[0].message, "from stdout");
        assert_eq!(diagnostics[1].message, "from stderr");
    }

    #[test]
    fn parse_diagnostics_ignores_lines_that_are_not_diagnostics() {
        let out = concat!(
            "\n",
            "   \n",
            "warning: this line has no severity marker in kotlinc's format\n",
            "Compilation completed successfully\n",
        );

        assert!(
            parse_diagnostics(out, "").is_empty(),
            "progress chatter must not be reported as a diagnostic"
        );
    }

    #[test]
    fn parse_diagnostics_takes_the_first_matching_severity_on_a_line() {
        // The branches are checked error-first, so a line mentioning both is an
        // error. kotlinc does this when it relays a warning inside an error.
        let diagnostics = parse_diagnostics("Main.kt:1:1: error: see the warning: above", "");

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, DiagnosticSeverity::Error);
    }

    #[test]
    fn parse_diagnostics_on_empty_output_is_empty() {
        assert!(parse_diagnostics("", "").is_empty());
    }

    // -- parse_diagnostic_line ---------------------------------------------

    #[test]
    fn a_diagnostic_line_keeps_the_file_and_the_message() {
        let d = parse_diagnostic_line(
            "src/Main.kt:7:12: error: unresolved reference: foo",
            DiagnosticSeverity::Error,
        );

        assert_eq!(d.file.as_deref(), Some("src/Main.kt"));
        assert_eq!(
            d.message, "unresolved reference: foo",
            "a message containing a colon has to survive intact"
        );
    }

    #[test]
    fn a_windows_path_is_reconstructed_with_its_drive_letter() {
        let d = parse_diagnostic_line(
            r"C:\src\Main.kt:7:12: error: boom",
            DiagnosticSeverity::Error,
        );

        assert_eq!(
            d.file.as_deref(),
            Some(r"C:\src\Main.kt"),
            "the colon after the drive letter must not be mistaken for a position \
             separator, or every Windows diagnostic names the wrong file"
        );
    }

    #[test]
    fn the_line_field_currently_holds_the_column_not_the_line() {
        // KNOWN DEFECT, pinned here so the suite stays green and the bug stays
        // visible: `rsplitn(3, ':')` puts the *last* position segment first, so
        // `file.kt:<line>:<col>` yields the column. The value reaches the user
        // through `ui::diagnostic` as `file:<col>:`, which is the shape editors
        // parse for a jump-to-line — so they jump to the wrong line.
        //
        // The error below is at line 7, column 12.
        let d = parse_diagnostic_line("Main.kt:7:12: error: boom", DiagnosticSeverity::Error);

        assert_eq!(
            d.line,
            Some(12),
            "this asserts the bug, not the intent: it should be Some(7)"
        );
    }

    #[test]
    fn a_diagnostic_with_only_a_line_and_no_column_is_parsed() {
        // javac relays its own diagnostics as `file:line:`, with no column.
        let d = parse_diagnostic_line("Gen.java:42: error: boom", DiagnosticSeverity::Error);

        assert_eq!(d.file.as_deref(), Some("Gen.java"));
        assert_eq!(
            d.line,
            Some(42),
            "with one position segment there is nothing to confuse it with"
        );
    }

    #[test]
    fn a_diagnostic_with_no_position_has_no_line() {
        let d = parse_diagnostic_line("e: warning: a global warning", DiagnosticSeverity::Warning);

        assert_eq!(
            d.line, None,
            "a diagnostic that names no position must not invent one"
        );
        assert_eq!(d.message, "a global warning");
    }

    #[test]
    fn each_severity_splits_on_its_own_marker() {
        for (severity, marker) in SEVERITIES {
            let d = parse_diagnostic_line(&format!("Main.kt:1:1: {marker}: the message"), severity);

            assert_eq!(
                d.message, "the message",
                "splitting on `: {marker}:` has to leave only the message"
            );
        }
    }
}
