//! Running the compiled tests and reporting what came back.
//!
//! Two ways in: the JUnit Platform console launcher scans the classpath and
//! finds tests itself, and without it each `fun main()` is run in turn. The
//! launcher is preferred whenever one is on the test classpath.

use std::path::{Path, PathBuf};
use std::process::Output;

use kargo_util::errors::KargoError;
use kargo_util::ui;

use super::{discovery, Session};

/// Run the tests, whichever way the project supports.
pub(super) fn run(session: &Session<'_>, unit: &kargo_compiler::unit::CompilationUnit) -> miette::Result<Output> {
    let classpath = run_classpath(session, unit);
    match launcher_jar(session) {
        Some(jar) => run_with_junit(session, &jar, &classpath),
        None => run_each_main(session, unit, &classpath),
    }
}

/// Turn the process result into this command's exit status.
pub(super) fn report(output: &Output) -> miette::Result<()> {
    ui::relay_stdout(&String::from_utf8_lossy(&output.stdout));
    ui::relay_stderr(&String::from_utf8_lossy(&output.stderr));

    if output.status.success() {
        ui::status("Finished", "test result: ok");
        return Ok(());
    }

    let code = output.status.code().unwrap_or(1);
    Err(KargoError::TestFailure {
        message: format!("Tests failed (exit code {code})"),
    }
    .into())
}

/// The `-cp` string the test JVM runs with.
fn run_classpath(session: &Session<'_>, unit: &kargo_compiler::unit::CompilationUnit) -> String {
    let build = session.build;
    let mut entries = vec![
        session.test_classes_dir.to_string_lossy().to_string(),
        build.classes_dir.to_string_lossy().to_string(),
    ];

    let resources = build.build_dir.join("resources");
    if resources.is_dir() {
        entries.push(resources.to_string_lossy().to_string());
    }

    // The compile classpath already resolved these, so reuse it rather than
    // re-deriving which jars the runtime needs.
    entries.extend(unit.classpath.iter().skip(1).map(|p| p.to_string_lossy().to_string()));

    entries.join(if cfg!(windows) { ";" } else { ":" })
}

/// The console launcher to use, preferring one the project resolved itself.
fn launcher_jar(session: &Session<'_>) -> Option<PathBuf> {
    session
        .build
        .classpath
        .test_jars
        .iter()
        .find(|p| {
            p.file_name()
                .map(|f| f.to_string_lossy().contains("junit-platform-console-standalone"))
                .unwrap_or(false)
        })
        .cloned()
        .or_else(|| session.junit_standalone.clone())
}

fn run_with_junit(session: &Session<'_>, jar: &Path, classpath: &str) -> miette::Result<Output> {
    let mut cmd = session
        .java()
        .arg("-jar")
        .arg(jar.to_string_lossy().to_string())
        .arg("execute")
        .arg("--class-path")
        .arg(classpath)
        .arg("--scan-class-path");

    if let Some(f) = session.filter {
        cmd = cmd.arg("--include-classname").arg(f);
    }

    cmd.exec().map_err(|e| {
        KargoError::ProcessSpawn {
            program: "JUnit".to_string(),
            message: e.to_string(),
        }
        .into()
    })
}

/// Run every entry point in turn, reporting the last one's result.
fn run_each_main(
    session: &Session<'_>,
    unit: &kargo_compiler::unit::CompilationUnit,
    classpath: &str,
) -> miette::Result<Output> {
    let mains = discovery::detect_test_main_classes(&unit.sources, session.project_dir);
    if mains.is_empty() {
        return Err(KargoError::NoTestsFound {
            message: "No runnable tests found".to_string(),
            help: "Add `fun main()` to a test file, or depend on \
                   kotlin-test-junit or junit5 to run JUnit tests"
                .to_string(),
        }
        .into());
    }

    let mut last = None;
    for main_class in &mains {
        if session.filter.is_some_and(|f| !main_class.contains(f)) {
            continue;
        }

        let result = session
            .java()
            .arg("-cp")
            .arg(classpath)
            .arg(main_class)
            .exec()
            .map_err(|e| KargoError::ProcessSpawn {
                program: main_class.to_string(),
                message: e.to_string(),
            })?;
        last = Some(result);
    }

    last.ok_or_else(|| {
        KargoError::NoTestsFound {
            message: "No test classes matched the filter".to_string(),
            help: "The filter is a substring match on the fully qualified test name".to_string(),
        }
        .into()
    })
}
