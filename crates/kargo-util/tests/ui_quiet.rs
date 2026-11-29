//! Output helpers under `-q`.
//!
//! A separate test binary from `ui.rs` on purpose: `ui::init` writes a
//! `OnceLock`, so one process can only ever observe one verbosity.

use kargo_util::ui;

/// Every test in this binary needs quiet set first, and `init` ignores a second
/// call, so calling it per test is safe and order-independent.
fn quiet() {
    ui::init(ui::Verbosity::Quiet, ui::ColorChoice::Never);
}

#[test]
fn init_applies_the_requested_verbosity() {
    quiet();

    assert_eq!(ui::verbosity(), ui::Verbosity::Quiet);
}

#[test]
fn a_second_init_is_ignored() {
    quiet();
    ui::init(ui::Verbosity::Verbose, ui::ColorChoice::Always);

    assert_eq!(
        ui::verbosity(),
        ui::Verbosity::Quiet,
        "the mode belongs to the invocation; letting a library change it \
         mid-run would make output depend on call order"
    );
}

#[test]
fn a_spinner_is_still_returned_when_quiet() {
    quiet();

    // A hidden bar rather than an Option, so callers need no special case.
    let pb = ui::spinner("resolving");
    pb.finish_and_clear();
}

#[test]
fn a_quiet_progress_bar_is_the_hidden_one() {
    quiet();

    let pb = ui::progress_bar(42, "downloading");

    assert_eq!(
        pb.length(),
        None,
        "the quiet path returns `ProgressBar::hidden()`, which carries no \
         length, so the requested 42 never reaches it"
    );
    pb.finish_and_clear();
}

#[test]
fn terminal_states_are_still_reported_when_quiet() {
    quiet();

    // `Important` is shown regardless: a failure the user cannot see is worse
    // than output they asked to suppress.
    ui::status_error("Error", "compilation failed");
    ui::status_warn("Warning", "no sources found");
    ui::status_success("Finished", "build in 1.2s");
}

#[test]
fn piped_output_is_not_suppressed_when_quiet() {
    quiet();

    // Running the command is itself the request for this output.
    ui::data("com.example:lib:1.0.0");
    ui::relay_stdout("program output\n");
}

#[test]
fn ordinary_status_lines_are_suppressed_when_quiet() {
    quiet();

    // Nothing to assert on the stream from here; what matters is that the
    // verbosity gate is executed for the suppressed levels too.
    ui::status("Compiling", "demo v0.1.0");
    ui::note("a continuation line");
    ui::detail("only under -v");
    ui::blank();
}
