//! Installing completion scripts where a shell will find them, and keeping
//! them current when the binary that generated them is replaced.

mod record;
mod shell;

use std::collections::BTreeSet;
use std::path::Path;

use kargo_util::errors::KargoError;
use kargo_util::process::CommandBuilder;
use kargo_util::ui;

pub use shell::{Activation, Location};

/// Write `script` where `shell` looks for it, and remember that it is there.
///
/// Returns the location, so the caller can report the path along with whatever
/// line the shell still needs in an rc file.
pub fn install(shell: &str, script: &str) -> miette::Result<Location> {
    let location = shell::location(shell).ok_or_else(|| KargoError::Usage {
        message: format!("Kargo does not know where `{shell}` keeps completion scripts"),
        help: format!("Write it where your shell reads it:\n  kargo completions {shell} > <path>"),
    })?;

    write(&location.path, script)?;
    record::remember(&record::path(), shell)?;

    Ok(location)
}

/// Rewrite every installed completion script by asking `kargo` for it again.
///
/// Takes the binary to run rather than locating one, because the caller is
/// `kargo self update` and the binary that matters is the one that has just
/// replaced the running process. A script describes a command surface, and the
/// process doing the updating knows only the surface it was compiled with -- so
/// re-invoking the new binary is the mechanism here, not a shortcut.
///
/// Returns the shells rewritten, empty when nothing was ever installed -- which
/// is also when it says nothing at all, since `self update` must not grow a
/// line for a feature the user never used.
///
/// An unreadable record is a warning for the same reason a failed shell is.
pub fn refresh(kargo: &Path) -> Vec<String> {
    match record::load(&record::path()) {
        Ok(installed) => reinstall(kargo, &installed.shells),
        Err(report) => {
            ui::status_warn("Warning", &format!("completions not refreshed: {report}"));
            Vec::new()
        }
    }
}

/// Reinstall for each shell, warning rather than stopping on one that fails,
/// and reporting the ones that worked.
///
/// This runs after the new binary is already in place, so a shell that fails
/// here costs stale completions and nothing else -- not a reason to report an
/// upgrade that succeeded as a failure.
fn reinstall(kargo: &Path, shells: &BTreeSet<String>) -> Vec<String> {
    let mut refreshed = Vec::new();

    for shell in shells {
        match reinstall_one(kargo, shell) {
            Ok(()) => refreshed.push(shell.clone()),
            Err(report) => ui::status_warn("Warning", &format!("{shell} completions not refreshed: {report}")),
        }
    }

    if !refreshed.is_empty() {
        ui::note(&format!("refreshed completions for {}", refreshed.join(", ")));
    }

    refreshed
}

fn reinstall_one(kargo: &Path, shell: &str) -> miette::Result<()> {
    let output = CommandBuilder::new(kargo.display().to_string())
        .args(["completions", shell, "--install"])
        .exec()?;

    if output.status.success() {
        return Ok(());
    }

    Err(KargoError::ProcessSpawn {
        program: format!("kargo completions {shell} --install"),
        message: first_line(&String::from_utf8_lossy(&output.stderr)),
    }
    .into())
}

/// The child's own message, which is the first line it wrote to stderr.
fn first_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no output")
        .to_string()
}

fn write(path: &Path, script: &str) -> miette::Result<()> {
    if let Some(dir) = path.parent() {
        kargo_util::fs::ensure_dir(dir).map_err(|e| fs_error("create", dir, &e))?;
    }

    std::fs::write(path, script).map_err(|e| fs_error("write", path, &e))?;

    Ok(())
}

/// A filesystem failure, named by what was attempted and on which path.
///
/// One helper rather than a `map_err` body per call site: installing a script
/// touches four paths across this module and its record, and every one of them
/// has the same thing to say about a failure.
fn fs_error(action: &str, path: &Path, cause: &std::io::Error) -> KargoError {
    KargoError::Fs {
        message: format!("failed to {action} {}: {cause}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A fake `kargo` that writes to stderr and exits with `code`, so the
    /// private `reinstall` can be driven without a built binary.
    fn stub(dir: &Path, code: i32) -> PathBuf {
        #[cfg(windows)]
        {
            let path = dir.join("kargo.bat");
            let body = format!("@echo off\r\necho stub refused 1>&2\r\nexit /b {code}\r\n");
            std::fs::write(&path, body).expect("the temp dir is writable");
            path
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;

            let path = dir.join("kargo");
            let body = format!("#!/bin/sh\necho stub refused >&2\nexit {code}\n");
            std::fs::write(&path, body).expect("the temp dir is writable");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("the temp dir is writable");
            path
        }
    }

    fn shells(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    #[test]
    fn a_shell_that_reinstalls_cleanly_is_reported_refreshed() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let refreshed = reinstall(&stub(tmp.path(), 0), &shells(&["bash"]));

        assert_eq!(
            refreshed,
            vec!["bash".to_string()],
            "`self update` reports what it refreshed, so it has to be told"
        );
    }

    #[test]
    fn a_failing_shell_is_skipped_rather_than_stopping_the_others() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let refreshed = reinstall(&stub(tmp.path(), 1), &shells(&["bash", "zsh"]));

        assert!(
            refreshed.is_empty(),
            "both shells failed here; what matters is that the loop ran to the end \
             and returned instead of propagating: {refreshed:?}"
        );
    }

    #[test]
    fn a_kargo_that_will_not_run_leaves_the_refresh_empty() {
        let refreshed = reinstall(Path::new("kargo-not-on-this-machine"), &shells(&["bash"]));

        assert!(
            refreshed.is_empty(),
            "the update has already succeeded by now; a failed spawn is a warning"
        );
    }

    #[test]
    fn writing_a_script_creates_the_directory_the_shell_reads() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("share").join("bash-completion").join("kargo");

        write(&path, "# script\n").expect("the temp dir is writable");

        assert_eq!(
            std::fs::read_to_string(&path).expect("the file we just wrote"),
            "# script\n",
            "the completion directory does not exist on a fresh machine, so installing has to create it"
        );
    }

    #[test]
    fn a_script_that_cannot_be_written_names_the_path() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let in_the_way = tmp.path().join("not-a-directory");
        std::fs::write(&in_the_way, "").expect("the temp dir is writable");

        let no_directory = write(
            &in_the_way.join("completions").join("kargo"),
            "# script
",
        )
        .expect_err("a file cannot hold a directory");
        let no_file = write(
            tmp.path(),
            "# script
",
        )
        .expect_err("a directory cannot hold a script");

        for err in [no_directory, no_file] {
            assert!(
                err.to_string().contains("not-a-directory")
                    || err.to_string().contains(&tmp.path().display().to_string()),
                "a user told only that installing failed cannot fix the path: {err}"
            );
        }
    }

    #[test]
    fn the_childs_message_is_its_first_non_empty_line() {
        assert_eq!(first_line("\n\n  boom  \nand more\n"), "boom");
        assert_eq!(
            first_line("   \n"),
            "no output",
            "a silent failure still has to say something"
        );
    }
}
