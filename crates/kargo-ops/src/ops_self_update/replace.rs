//! Putting a downloaded binary where the running one is.

use std::fs;
use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

pub(super) fn binary(new_binary: &Path, current_exe: &Path) -> miette::Result<()> {
    let staging = staging_path(current_exe);

    if let Err(e) = fs::copy(new_binary, &staging) {
        let _ = fs::remove_file(&staging);
        return Err(install_failed(current_exe, None, &e));
    }

    #[cfg(unix)]
    set_executable(&staging);

    let installed = install(&staging, current_exe);
    if installed.is_err() {
        let _ = fs::remove_file(&staging);
    }

    installed
}

// Unique to the process: two `self update` runs beside each other must not copy
// over, or clean up, each other's staging file.
fn staging_path(current_exe: &Path) -> PathBuf {
    current_exe.with_extension(format!("new-{}", std::process::id()))
}

// `rename(2)` within a directory replaces the target atomically, so the path is
// never missing and never holds a partial file, and the running process keeps
// the inode it was started from. Nothing is moved aside, so there is nothing to
// roll back.
#[cfg(unix)]
fn install(staging: &Path, current_exe: &Path) -> miette::Result<()> {
    fs::rename(staging, current_exe).map_err(|e| install_failed(current_exe, None, &e))
}

// Windows refuses to rename over a running executable, so the running one moves
// aside first and a failure rolls back from there. Unlike the atomic rename,
// that leaves a window in which the target is absent; it is the price of
// replacing a live binary at all.
#[cfg(not(unix))]
fn install(staging: &Path, current_exe: &Path) -> miette::Result<()> {
    let backup = current_exe.with_extension("old");

    fs::rename(current_exe, &backup).map_err(|e| KargoError::Toolchain {
        message: format!(
            "Cannot rename current binary to {}: {e}\n  \
             You may need to run with elevated permissions.",
            backup.display()
        ),
    })?;

    if let Err(e) = fs::rename(staging, current_exe) {
        return Err(roll_back(current_exe, &backup, &e));
    }

    if let Err(e) = fs::remove_file(&backup) {
        tracing::warn!("Failed to remove backup file {}: {e}", backup.display());
    }

    Ok(())
}

#[cfg(not(unix))]
fn roll_back(current_exe: &Path, backup: &Path, e: &std::io::Error) -> miette::Error {
    match fs::rename(backup, current_exe) {
        Ok(()) => install_failed(current_exe, None, e),
        Err(revert_err) => {
            tracing::warn!("Failed to restore backup {}: {revert_err}", backup.display());
            install_failed(current_exe, Some(backup), e)
        }
    }
}

// `backup` is `Some` only while one is still on disk. Naming a path that was
// never written, or has already been renamed back, sends the user to recover
// from nothing — or to overwrite a working install with a stale copy.
fn install_failed(current_exe: &Path, backup: Option<&Path>, e: &std::io::Error) -> miette::Error {
    let recovery = match backup {
        Some(backup) => format!(
            "The binary that was running is at {}; rename it back over {} to recover.",
            backup.display(),
            current_exe.display()
        ),
        None => format!(
            "{} is unchanged, and is still the binary you were running.",
            current_exe.display()
        ),
    };

    KargoError::Toolchain {
        message: format!(
            "Failed to install new binary to {}: {e}\n  {recovery}",
            current_exe.display()
        ),
    }
    .into()
}

// The mode goes on the staging copy, before the rename, so the target is never
// a binary nobody can run.
#[cfg(unix)]
fn set_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = fs::set_permissions(path, fs::Permissions::from_mode(0o755)) {
        tracing::warn!("Failed to set permissions on {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn binaries(dir: &Path) -> (PathBuf, PathBuf) {
        let current = dir.join("kargo-current");
        let new = dir.join("kargo-new");
        fs::write(&current, b"old version").expect("the temp file is writable");
        fs::write(&new, b"new version").expect("the temp file is writable");
        (current, new)
    }

    #[test]
    fn binary_installs_the_new_bytes_and_leaves_nothing_beside_them() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, new) = binaries(tmp.path());

        binary(&new, &current).expect("replacing a plain file succeeds");

        assert_eq!(
            fs::read(&current).ok().as_deref(),
            Some(b"new version".as_slice()),
            "the installed binary is the downloaded one"
        );
        assert!(
            !staging_path(&current).exists(),
            "the staging copy is renamed into place, so nothing is left beside the binary"
        );
        assert!(
            !current.with_extension("old").exists(),
            "no backup outlives a successful install, so none can be mistaken for a \
             rollback that is still needed"
        );
    }

    #[test]
    fn binary_keeps_the_target_when_the_copy_fails() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, _) = binaries(tmp.path());
        let new = tmp.path().join("kargo-dir");
        fs::create_dir(&new).expect("the temp dir is writable");

        let err = binary(&new, &current).expect_err("a directory cannot be copied over a file");

        assert!(
            err.to_string().contains("Failed to install new binary"),
            "the message names the step that failed: {err}"
        );
        assert_eq!(
            fs::read(&current).ok().as_deref(),
            Some(b"old version".as_slice()),
            "the copy lands beside the target, so a failed copy cannot touch it"
        );
        assert!(
            !staging_path(&current).exists(),
            "a failed copy leaves no half-written file beside the binary"
        );
        assert!(
            err.to_string().contains("unchanged"),
            "nothing was moved aside, so the message must not send the user to a backup: {err}"
        );
    }

    #[test]
    fn staging_path_is_unique_to_the_process() {
        let staging = staging_path(Path::new("/opt/kargo/kargo"));

        assert!(
            staging.to_string_lossy().ends_with(&std::process::id().to_string()),
            "a concurrent update must not share the staging file: {}",
            staging.display()
        );
    }

    #[test]
    fn install_failed_names_the_backup_only_while_one_is_left() {
        let e = std::io::Error::other("no space left on device");
        let current = Path::new("/opt/kargo/kargo");

        let left = install_failed(current, Some(Path::new("/opt/kargo/kargo.old")), &e).to_string();
        let gone = install_failed(current, None, &e).to_string();

        assert!(
            left.contains("kargo.old") && left.contains("rename it back"),
            "renaming the backup is the whole recovery, so the message has to name it: {left}"
        );
        assert!(
            !gone.contains(".old"),
            "no backup was left, so nothing may point at one: {gone}"
        );
        assert!(
            gone.contains("unchanged"),
            "the install the user has still works, and the message has to say so: {gone}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn binary_replaces_a_read_only_target() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, new) = binaries(tmp.path());
        fs::set_permissions(&current, fs::Permissions::from_mode(0o555)).expect("the temp file is chmod-able");

        binary(&new, &current).expect("a read-only binary is replaced by a rename");

        assert_eq!(
            fs::read(&current).ok().as_deref(),
            Some(b"new version".as_slice()),
            "the target is never opened for writing, so its own mode cannot block the install"
        );
    }

    #[cfg(unix)]
    #[test]
    fn binary_installs_a_file_that_can_be_run() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, new) = binaries(tmp.path());

        binary(&new, &current).expect("replacing a plain file succeeds");

        let mode = fs::metadata(&current)
            .expect("the installed binary is there")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o755,
            "the mode set on the staging copy survives the rename"
        );
    }

    #[cfg(not(unix))]
    #[test]
    fn binary_fails_when_there_is_nothing_to_move_aside() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let new = tmp.path().join("kargo-new");
        fs::write(&new, b"new version").expect("the temp file is writable");
        let current = tmp.path().join("kargo-absent");

        let err = binary(&new, &current).expect_err("the running binary has to exist to be moved aside");

        assert!(
            err.to_string().contains("rename"),
            "the message names the step that failed: {err}"
        );
        assert!(
            !staging_path(&current).exists(),
            "the staging copy is cleaned up when the rename aside fails"
        );
    }

    #[cfg(not(unix))]
    #[test]
    fn binary_keeps_the_target_when_the_backup_cannot_be_made() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, new) = binaries(tmp.path());
        fs::create_dir(current.with_extension("old")).expect("the temp dir is writable");

        let err = binary(&new, &current).expect_err("the backup cannot be a directory");

        assert!(
            err.to_string().contains("rename"),
            "the message names the step that failed: {err}"
        );
        assert_eq!(
            fs::read(&current).ok().as_deref(),
            Some(b"old version".as_slice()),
            "the target is untouched when the rename aside fails, never absent"
        );
        assert!(
            !staging_path(&current).exists(),
            "the staging copy is cleaned up when the rename aside fails"
        );
    }

    #[cfg(not(unix))]
    #[test]
    fn binary_overwrites_a_stale_backup() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let (current, new) = binaries(tmp.path());
        fs::write(current.with_extension("old"), b"ancient version").expect("the temp file is writable");

        binary(&new, &current).expect("a stale backup does not block an update");

        assert_eq!(
            fs::read(&current).ok().as_deref(),
            Some(b"new version".as_slice()),
            "a backup left by an interrupted update does not block the next one"
        );
        assert!(
            !current.with_extension("old").exists(),
            "the stale backup is cleaned up along with the new one"
        );
    }
}
