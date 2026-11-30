//! `kargo completions` end to end: every accepted shell gets a script on
//! stdout, and an unknown shell fails while parsing rather than at run time.

use assert_cmd::Command;
use predicates::prelude::*;

#[allow(deprecated)]
fn kargo_cmd() -> Command {
    Command::cargo_bin("kargo").unwrap()
}

/// Assert the script for `shell` reaches stdout and knows the command surface.
///
/// `toolchain` is the probe: every generator spells the subcommand names into
/// its script, so a script missing one was generated from the wrong `Command`.
fn assert_script_for(shell: &str) {
    kargo_cmd()
        .args(["completions", shell])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not())
        .stdout(predicate::str::contains("kargo"))
        .stdout(predicate::str::contains("toolchain"));
}

#[test]
fn bash_gets_a_script() {
    assert_script_for("bash");
}

#[test]
fn zsh_gets_a_script() {
    assert_script_for("zsh");
}

#[test]
fn fish_gets_a_script() {
    assert_script_for("fish");
}

#[test]
fn powershell_gets_a_script() {
    assert_script_for("powershell");
}

#[test]
fn elvish_gets_a_script() {
    assert_script_for("elvish");
}

#[test]
fn an_unknown_shell_is_rejected_while_parsing() {
    // Exit 2 is the documented "invoked incorrectly" status, and it is clap
    // that produces it: the shell is a value-enum argument, not a string the
    // handler validates afterwards.
    kargo_cmd()
        .args(["completions", "ksh"])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("invalid value 'ksh'"));
}

#[test]
fn a_missing_shell_is_rejected_while_parsing() {
    kargo_cmd()
        .args(["completions"])
        .assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("<SHELL>"));
}

#[test]
fn the_script_is_not_suppressed_by_quiet() {
    // `ui::data` writes the one stream `-q` must not touch; a user piping the
    // script into a file has no reason to also want kargo's status lines.
    kargo_cmd()
        .args(["completions", "bash", "--quiet"])
        .assert()
        .success()
        .stdout(predicate::str::contains("toolchain"));
}
