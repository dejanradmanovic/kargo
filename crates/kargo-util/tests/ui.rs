//! Output helpers at the default verbosity.
//!
//! `ui` owns verbosity, colour and glyph fallback for the whole workspace, so
//! a raw `println!` silently opts out of all three. The quiet-mode half of the
//! contract is in `ui_quiet.rs`: `init` writes a `OnceLock`, so each verbosity
//! needs its own test binary.

use kargo_util::ui;

#[test]
fn verbosity_derives_default_as_normal() {
    assert_eq!(
        ui::Verbosity::default(),
        ui::Verbosity::Normal,
        "the getter below falls back to this, so the derive is what makes an \
         uninitialised process print normal status output"
    );
}

#[test]
fn the_default_verbosity_is_normal() {
    assert_eq!(
        ui::verbosity(),
        ui::Verbosity::Normal,
        "a library used before `init` must not be silent"
    );
}

#[test]
fn a_spinner_can_be_created_and_finished() {
    // `is_hidden` reflects indicatif's own terminal detection, not the
    // verbosity gate, so it says nothing here -- a captured stderr is never a
    // terminal. What this covers is the style template and the tick setup.
    let pb = ui::spinner("resolving");
    pb.finish_and_clear();
}

#[test]
fn a_progress_bar_carries_the_length_it_was_given() {
    let pb = ui::progress_bar(42, "downloading");

    assert_eq!(
        pb.length(),
        Some(42),
        "a determinate bar needs its length; the quiet path returns a hidden \
         bar with none, which is how the two branches are told apart"
    );
    pb.finish_and_clear();
}

/// Both bar constructors `.expect("valid template")` on their style, so an
/// invalid template is a panic rather than an unstyled bar. Building one of
/// each is what keeps that from reaching a user.
#[test]
fn both_progress_styles_are_valid_templates() {
    ui::spinner("a").finish_and_clear();
    ui::progress_bar(1, "b").finish_and_clear();
}

#[test]
fn every_status_helper_writes_without_panicking() {
    // These go to stderr, which the harness captures. The value here is
    // coverage of the glyph resolution and the verbosity gate on each level,
    // which a terminal-less CI run would otherwise never execute.
    ui::status("Compiling", "demo v0.1.0");
    ui::status_info("Conflicts", "none");
    ui::status_success("Finished", "build in 1.2s");
    ui::status_warn("Warning", "no sources found");
    ui::status_error("Error", "compilation failed");
    ui::note("a continuation line");
    ui::detail("only under -v");
    ui::blank();
}

#[test]
fn elapsed_renders_two_decimals_of_seconds() {
    assert_eq!(
        ui::elapsed(std::time::Duration::from_millis(1234)),
        "1.23s",
        "every closing line reports its duration to the same precision"
    );
    assert_eq!(
        ui::elapsed(std::time::Duration::ZERO),
        "0.00s",
        "a command that finished instantly still says so in seconds"
    );
    assert_eq!(
        ui::elapsed(std::time::Duration::from_secs(90)),
        "90.00s",
        "seconds rather than minutes, so the number stays comparable between runs"
    );
}

#[test]
fn data_writes_the_line_it_is_given() {
    // The only helper that writes to stdout, which is reserved for output a
    // caller may pipe.
    ui::data("com.example:lib:1.0.0");
}

#[test]
fn relaying_child_output_does_not_panic_on_an_empty_string() {
    ui::relay_stdout("");
    ui::relay_stderr("");
    ui::relay_stdout("program output\n");
}

#[test]
fn a_diagnostic_is_written_verbatim() {
    ui::diagnostic("src/Main.kt:7: error: unresolved reference");
}
