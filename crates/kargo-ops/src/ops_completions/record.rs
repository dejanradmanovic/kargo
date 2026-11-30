//! Which shells have an installed completion script.
//!
//! Only the shell names are kept, never the paths: a path is derived from the
//! shell and the environment, and recording one would pin a refresh to where
//! the file went on the machine that installed it. The name is also exactly
//! what `kargo completions <shell> --install` takes, which is how a refresh
//! rewrites the file.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use kargo_util::errors::KargoError;

use super::fs_error;

const HEADER: &str = "# Written by `kargo completions --install`, and rewritten by\n\
                      # `kargo self update`. Delete a line to stop refreshing that shell.\n\n";

/// The record file's contents.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Installed {
    /// The shells with a script on disk, sorted and deduplicated.
    #[serde(default)]
    pub shells: BTreeSet<String>,
}

/// The record's path. `KARGO_HOME` moves it with everything else Kargo keeps.
pub fn path() -> PathBuf {
    kargo_util::dirs_path().join("completions.toml")
}

/// Read the record at `file`, or an empty one when nothing is installed yet.
pub fn load(file: &Path) -> miette::Result<Installed> {
    if !file.exists() {
        return Ok(Installed::default());
    }

    let content = std::fs::read_to_string(file).map_err(|e| fs_error("read", file, &e))?;

    toml::from_str(&content).map_err(|e| {
        KargoError::Config {
            message: format!("{} is not readable as a completions record: {e}", file.display()),
        }
        .into()
    })
}

/// Record that `shell` has an installed script, leaving the other shells alone.
///
/// Installing the same shell twice is a no-op here, which is what makes a
/// refresh -- which reinstalls every recorded shell -- safe to run repeatedly.
pub fn remember(file: &Path, shell: &str) -> miette::Result<()> {
    let mut installed = load(file)?;
    installed.shells.insert(shell.to_string());

    let body = toml::to_string_pretty(&installed).map_err(|e| KargoError::Config {
        message: format!("failed to serialize the completions record: {e}"),
    })?;

    if let Some(dir) = file.parent() {
        kargo_util::fs::ensure_dir(dir).map_err(|e| fs_error("create", dir, &e))?;
    }

    std::fs::write(file, format!("{HEADER}{body}")).map_err(|e| fs_error("write", file, &e))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record_in(dir: &Path) -> PathBuf {
        dir.join("nested").join("completions.toml")
    }

    /// `load` and `remember` are private to the module; these drive them
    /// against a record file in a temp dir rather than `path()`, which reads
    /// the environment.
    #[test]
    fn nothing_installed_reads_as_an_empty_record() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let installed = load(&record_in(tmp.path())).expect("a missing record is not a failure");

        assert!(
            installed.shells.is_empty(),
            "a first install must not have to create the record before reading it"
        );
    }

    #[test]
    fn a_remembered_shell_reads_back() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let file = record_in(tmp.path());

        remember(&file, "bash").expect("the temp dir is writable");

        assert_eq!(
            load(&file).expect("what we just wrote parses").shells,
            BTreeSet::from(["bash".to_string()]),
            "the refresh has nothing to go on but this"
        );
    }

    #[test]
    fn remembering_twice_leaves_one_entry() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let file = record_in(tmp.path());

        remember(&file, "zsh").expect("the temp dir is writable");
        remember(&file, "zsh").expect("the temp dir is writable");
        remember(&file, "bash").expect("the temp dir is writable");

        assert_eq!(
            load(&file).expect("the record parses").shells,
            BTreeSet::from(["bash".to_string(), "zsh".to_string()]),
            "reinstalling a shell should not add a second line, and must not drop another shell"
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_or_written_names_the_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let in_the_way = tmp.path().join("not-a-directory");
        std::fs::write(&in_the_way, "").expect("the temp dir is writable");

        // A directory stands in for every reason the real path might refuse:
        // the record lives in `KARGO_HOME`, which a user can point anywhere.
        let unreadable = load(tmp.path()).expect_err("a directory is not a record");
        let unwritable = remember(tmp.path(), "bash").expect_err("a directory cannot hold the record");
        let no_directory =
            remember(&in_the_way.join("completions.toml"), "bash").expect_err("a file cannot hold a directory");

        for err in [unreadable, unwritable, no_directory] {
            assert!(
                err.to_string().contains(&tmp.path().display().to_string()),
                "the path is the whole diagnosis for a record Kargo could not touch: {err}"
            );
        }
    }

    #[test]
    fn a_record_that_does_not_parse_is_an_error_naming_the_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let file = tmp.path().join("completions.toml");
        std::fs::write(&file, "shells = \"bash\"\n").expect("the temp dir is writable");

        let err = load(&file).expect_err("a string is not a list of shells");

        assert!(
            err.to_string().contains("completions.toml"),
            "a hand-edited record is the likely cause, so the message has to say which file: {err}"
        );
    }
}
