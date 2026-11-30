//! `ops_completions::install` and `refresh` against a temporary `KARGO_HOME`.
//!
//! Every shell here keeps its script under `KARGO_HOME`, so the override is
//! the whole isolation: bash, fish and zsh install into directories derived
//! from `HOME`, and redirecting that would move far more than Kargo's files.

use std::path::Path;
use std::sync::OnceLock;

use kargo_ops::ops_completions;

/// One temporary `KARGO_HOME` for this binary, set before anything reads it.
fn kargo_home() -> &'static Path {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::env::set_var("KARGO_HOME", tmp.path());
        tmp
    })
    .path()
}

/// `KARGO_HOME` is one variable for the whole process, and the empty-record
/// test has to point it somewhere nothing was installed, so the tests here
/// take turns rather than reading each other's directory.
fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn installing_writes_the_script_and_records_the_shell() {
    let _guard = exclusive();
    let home = kargo_home();

    let location = ops_completions::install("elvish", "# a script\n").expect("KARGO_HOME is writable");

    assert_eq!(
        std::fs::read_to_string(&location.path).expect("the installed script"),
        "# a script\n",
        "the script is the deliverable; the location is only how it is found"
    );
    assert!(
        location.path.starts_with(home),
        "elvish has no completion directory of its own, so the file is Kargo's to keep: {}",
        location.path.display()
    );

    let record = std::fs::read_to_string(home.join("completions.toml")).expect("the record");
    assert!(
        record.contains("elvish"),
        "`self update` refreshes what this record names, and nothing else: {record}"
    );
}

#[test]
fn installing_reports_the_line_the_shell_still_needs() {
    let _guard = exclusive();
    kargo_home();

    let location = ops_completions::install("powershell", "# a script\n").expect("KARGO_HOME is writable");

    let activation = location.activation.expect("powershell loads nothing by itself");
    assert!(
        activation.line.contains("kargo.ps1") && activation.rc_file.contains("PROFILE"),
        "a path with no instruction is not an installed completion: {activation:?}"
    );
}

#[test]
fn a_shell_kargo_has_no_location_for_is_a_usage_error() {
    let _guard = exclusive();
    kargo_home();

    let err = ops_completions::install("nushell", "# a script\n").expect_err("nushell has no known location");
    let message = format!("{err:?}");

    assert!(
        message.contains("nushell") && message.contains("kargo completions nushell"),
        "the next step is the redirect the user can run instead: {message}"
    );
}

#[test]
fn refreshing_with_nothing_installed_does_nothing() {
    let _guard = exclusive();
    let home = kargo_home();

    // An empty record is the state `kargo self update` meets on the machine of
    // everyone who never ran `--install`, so it needs a KARGO_HOME of its own.
    let empty = tempfile::tempdir().expect("a temp dir is available");
    std::env::set_var("KARGO_HOME", empty.path());
    let refreshed = ops_completions::refresh(Path::new("kargo"));
    std::env::set_var("KARGO_HOME", home);

    assert!(
        refreshed.expect("a missing record is not a failure").is_empty(),
        "`self update` must not grow a line for a feature the user never used"
    );
}
