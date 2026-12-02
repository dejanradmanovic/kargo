//! The incremental state directory, and the rules that discard it.
//!
//! The Build Tools API keeps its own caches -- source hashes, lookup tables,
//! the shrunk classpath snapshot -- in a working directory it owns. Those
//! caches describe a particular output directory compiled with particular
//! settings, so Kargo's job is to keep them across builds and throw them away
//! the moment that description stops holding.

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

// Records the settings the state was built under, beside the working directory
// rather than inside it: the implementation owns that directory and clears it
// whenever it compiles non-incrementally, which took the marker with it and
// made every build look like the first.
const SETTINGS_FILE: &str = "kargo-settings";

// Handed to the implementation, which owns it outright.
const WORK_DIR: &str = "work";

/// Where one unit's incremental state lives.
///
/// Beside the fingerprints rather than inside `build/`, for the reason
/// [`fingerprint::storage_dir`](crate::fingerprint::storage_dir) is: `build/`
/// holds compilation output alone. `kargo clean` reclaims both, and a variant
/// clean reclaims this subtree for that variant.
pub fn storage_dir(project_dir: &Path, target: &str, profile: &str, unit_name: &str) -> PathBuf {
    kargo_core::project::Metadata::Incremental
        .path(project_dir)
        .join(target)
        .join(profile)
        .join(unit_name)
}

/// The working directory to compile against, with any unusable state removed.
///
/// Two things make state unusable, and neither is detectable from inside it:
///
/// - **The settings changed.** `settings` is
///   [`fingerprint::settings_hash`](crate::fingerprint::settings_hash), so the
///   state is discarded on exactly the inputs the fingerprint's fast path
///   calls a change -- the compiler version, the classpath, the argument list.
///   One source of truth, so the two cannot disagree about what a setting is.
/// - **The output went away.** The caches name the classes they produced. If
///   `kargo clean` or a hand-deleted `build/` took those away, compiling
///   incrementally against the caches would leave the output holding only the
///   files this build happened to touch.
///
/// # Errors
///
/// `KargoError::Io` if stale state cannot be discarded, or if the working
/// directory and the settings file cannot be written.
pub fn prepare(dir: &Path, settings: &str, output_dir: &Path) -> miette::Result<PathBuf> {
    if let Some(reason) = staleness(dir, settings, output_dir) {
        tracing::debug!("discarding incremental state at {}: {reason}", dir.display());
        discard(dir)?;
    }

    let work = dir.join(WORK_DIR);
    std::fs::create_dir_all(&work).map_err(KargoError::Io)?;
    std::fs::write(dir.join(SETTINGS_FILE), settings).map_err(KargoError::Io)?;
    Ok(work)
}

// Answers why the state at `dir` cannot be used; `None` means it can.
fn staleness(dir: &Path, settings: &str, output_dir: &Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }

    match std::fs::read_to_string(dir.join(SETTINGS_FILE)) {
        Ok(stored) if stored == settings => {}
        Ok(_) => return Some("the compiler settings changed".into()),
        Err(_) => return Some("the state does not record what it was built under".into()),
    }

    if dir_is_empty(output_dir) {
        return Some(format!("{} holds no output", output_dir.display()));
    }
    None
}

/// Throw the state away, so the next compile is a full one.
///
/// Called directly when something outside the compiler replaces the output --
/// a build cache restore puts classes there that the caches never saw.
///
/// # Errors
///
/// `KargoError::Io` if the directory cannot be removed.
pub fn discard(dir: &Path) -> miette::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(KargoError::Io)?;
    }
    Ok(())
}

fn dir_is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut rd| rd.next().is_none()).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state directory already prepared under `settings`, with output beside
    /// it so only the settings are in question.
    fn prepared(root: &Path, settings: &str) -> (PathBuf, PathBuf) {
        let dir = root.join("state");
        let output = root.join("classes");
        std::fs::create_dir_all(&output).expect("the temp dir is writable");
        std::fs::write(output.join("Main.class"), b"bytecode").expect("the temp dir is writable");
        let work = prepare(&dir, settings, &output).expect("the temp dir is writable");
        std::fs::write(work.join("caches-jvm"), b"state").expect("the temp dir is writable");
        (dir, output)
    }

    /// What [`prepared`] wrote into the working directory, which is what the
    /// assertions below ask about the survival of.
    fn caches(dir: &Path) -> PathBuf {
        dir.join(WORK_DIR).join("caches-jvm")
    }

    #[test]
    fn state_built_under_the_same_settings_is_kept() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (dir, output) = prepared(tmp.path(), "settings-a");

        prepare(&dir, "settings-a", &output).expect("the temp dir is writable");

        assert!(
            caches(&dir).exists(),
            "an unchanged build has to reuse the caches, or every build is a full one"
        );
    }

    #[test]
    fn changed_settings_discard_the_state() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (dir, output) = prepared(tmp.path(), "settings-a");

        prepare(&dir, "settings-b", &output).expect("the temp dir is writable");

        assert!(
            !caches(&dir).exists(),
            "caches from another compiler version or classpath cannot be reasoned about"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(SETTINGS_FILE)).ok().as_deref(),
            Some("settings-b"),
            "the new settings have to be recorded, or the next build discards again"
        );
    }

    #[test]
    fn state_without_its_settings_marker_is_discarded() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (dir, output) = prepared(tmp.path(), "settings-a");
        std::fs::remove_file(dir.join(SETTINGS_FILE)).expect("the marker was just written");

        prepare(&dir, "settings-a", &output).expect("the temp dir is writable");

        assert!(
            !caches(&dir).exists(),
            "state that cannot say what it was built under could have been built under anything"
        );
    }

    #[test]
    fn state_is_discarded_when_the_output_is_gone() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (dir, output) = prepared(tmp.path(), "settings-a");
        std::fs::remove_dir_all(&output).expect("the output was just written");

        prepare(&dir, "settings-a", &output).expect("the temp dir is writable");

        assert!(
            !caches(&dir).exists(),
            "compiling incrementally into an emptied output dir would leave only the touched files"
        );
    }

    #[test]
    fn the_marker_survives_the_implementation_clearing_its_working_directory() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (dir, output) = prepared(tmp.path(), "settings-a");

        // What the implementation does when it falls back to a non-incremental
        // compile, which every first build is.
        std::fs::remove_dir_all(dir.join(WORK_DIR)).expect("the working directory was just created");

        prepare(&dir, "settings-a", &output).expect("the temp dir is writable");

        assert!(
            dir.join(SETTINGS_FILE).is_file(),
            "a marker inside the working directory would be cleared with it, and every build              would then look like the first"
        );
    }

    #[test]
    fn a_first_build_prepares_an_empty_directory() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let dir = tmp.path().join("state");

        let work = prepare(&dir, "settings-a", &tmp.path().join("absent")).expect("the temp dir is writable");

        assert!(work.is_dir(), "the backend is handed this path, so it has to exist");
        assert!(
            work.starts_with(&dir),
            "the working directory belongs to the state directory: {}",
            work.display()
        );
    }

    #[test]
    fn discarding_a_directory_that_was_never_there_is_not_an_error() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        discard(&tmp.path().join("never-created")).expect("nothing to remove is not a failure");
    }

    #[test]
    fn the_storage_dir_separates_targets_profiles_and_units() {
        let main = storage_dir(Path::new("/p"), "jvm", "dev", "main");
        let test = storage_dir(Path::new("/p"), "jvm", "dev", "test");

        assert_ne!(
            main, test,
            "two units sharing a working directory would each discard the other's caches"
        );
        assert!(
            main.ends_with(
                Path::new(".kargo")
                    .join("incremental")
                    .join("jvm")
                    .join("dev")
                    .join("main")
            ),
            "the state sits beside the fingerprints, not inside build/: {}",
            main.display()
        );
    }
}
