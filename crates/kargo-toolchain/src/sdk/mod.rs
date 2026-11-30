//! SDK detection and installation: JDK, Android SDK, Xcode.

mod android;
mod jdk;
mod xcode;

pub use android::*;
pub use jdk::*;
pub use xcode::*;

// Shared archive extraction helpers used by jdk and android submodules.

use std::fs;
use std::path::Path;
use std::process::Command;

use kargo_util::errors::KargoError;

// #131 baseline, not a reviewed exception: delete with the refactor. Only the
// `cfg(unix)` permissions block reaches depth 6, so this fires on Linux and
// macOS but not on Windows -- do not remove it because a Windows clippy run
// looks clean.
#[allow(clippy::excessive_nesting)]
fn extract_zip_to(zip_path: &Path, dest: &Path) -> miette::Result<()> {
    let file = fs::File::open(zip_path).map_err(KargoError::Io)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| KargoError::Toolchain {
        message: format!("Failed to open zip: {e}"),
    })?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| KargoError::Toolchain {
            message: format!("Zip entry error: {e}"),
        })?;
        // See the note in `install::extract_zip`: reject escaping paths rather
        // than rewriting them.
        let Some(rel_path) = entry.enclosed_name() else {
            return Err(KargoError::Toolchain {
                message: format!(
                    "{} contains an entry whose path escapes the archive root",
                    zip_path.display()
                ),
            }
            .into());
        };
        let out_path = dest.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(KargoError::Io)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(KargoError::Io)?;
            }
            let mut out = fs::File::create(&out_path).map_err(KargoError::Io)?;
            std::io::copy(&mut entry, &mut out).map_err(|e| KargoError::Toolchain {
                message: format!("Extract error: {e}"),
            })?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    if let Err(e) = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode)) {
                        tracing::warn!("Failed to set permissions on {}: {e}", out_path.display());
                    }
                }
            }
        }
    }
    Ok(())
}

fn extract_tarball_to(tar_gz_path: &Path, dest: &Path) -> miette::Result<()> {
    fs::create_dir_all(dest).map_err(KargoError::Io)?;

    let status = Command::new("tar")
        .args(["xzf", &tar_gz_path.to_string_lossy(), "-C"])
        .arg(dest)
        .status()
        .map_err(|e| KargoError::Toolchain {
            message: format!("Failed to run tar: {e}"),
        })?;

    if !status.success() {
        return Err(KargoError::Toolchain {
            message: format!("tar extraction failed for {}", tar_gz_path.display()),
        }
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a zip at `path` from `(entry name, contents)` pairs.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let file = fs::File::create(path).expect("the temp file is writable");
        let mut writer = zip::ZipWriter::new(file);
        for (name, contents) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("a zip entry can be started");
            writer.write_all(contents).expect("a zip entry is writable");
        }
        writer.finish().expect("the zip can be finalised");
    }

    #[test]
    fn extracting_a_zip_writes_every_entry_under_the_destination() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let archive = tmp.path().join("cmdline-tools.zip");
        write_zip(
            &archive,
            &[
                ("cmdline-tools/bin/sdkmanager", b"#!/bin/sh\n"),
                ("cmdline-tools/lib/sdkmanager-classpath.jar", b"jar bytes"),
            ],
        );
        let dest = tmp.path().join("out");

        extract_zip_to(&archive, &dest).expect("a well-formed zip extracts");

        assert_eq!(
            fs::read_to_string(dest.join("cmdline-tools").join("bin").join("sdkmanager")).ok(),
            Some("#!/bin/sh\n".to_string()),
            "the extracted bytes have to match what went in"
        );
        assert!(
            dest.join("cmdline-tools")
                .join("lib")
                .join("sdkmanager-classpath.jar")
                .is_file(),
            "nested directories are created on the way out"
        );
    }

    #[test]
    fn extracting_a_zip_refuses_an_entry_that_escapes_the_destination() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let archive = tmp.path().join("evil.zip");
        write_zip(&archive, &[("../escaped.txt", b"owned")]);
        let dest = tmp.path().join("out");

        let err =
            extract_zip_to(&archive, &dest).expect_err("an entry pointing outside the destination must not extract");

        assert!(
            err.to_string().contains("escapes the archive root"),
            "the message names the reason rather than a generic IO error: {err}"
        );
        assert!(
            !tmp.path().join("escaped.txt").exists(),
            "nothing may be written beside the destination directory"
        );
    }

    #[test]
    fn extracting_something_that_is_not_a_zip_fails() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let archive = tmp.path().join("truncated.zip");
        fs::write(&archive, b"not a zip").expect("the temp file is writable");

        let err =
            extract_zip_to(&archive, &tmp.path().join("out")).expect_err("a truncated download is not extractable");

        assert!(err.to_string().contains("zip"), "got: {err}");
    }

    #[test]
    fn extracting_a_missing_zip_fails() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            extract_zip_to(&tmp.path().join("absent.zip"), tmp.path()).is_err(),
            "there is nothing to extract"
        );
    }

    #[test]
    fn extracting_a_zip_creates_its_declared_directory_entries() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let archive = tmp.path().join("with-dirs.zip");
        {
            let file = fs::File::create(&archive).expect("the temp file is writable");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .add_directory("empty-dir/", zip::write::SimpleFileOptions::default())
                .expect("a directory entry can be added");
            writer.finish().expect("the zip can be finalised");
        }
        let dest = tmp.path().join("out");

        extract_zip_to(&archive, &dest).expect("a zip of only directories extracts");

        assert!(
            dest.join("empty-dir").is_dir(),
            "a directory entry has to become a directory, not a file"
        );
    }

    #[test]
    fn extracting_a_missing_tarball_fails() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        // `tar` itself reports the failure, so this covers the non-zero-status
        // arm rather than the spawn one.
        assert!(
            extract_tarball_to(&tmp.path().join("absent.tar.gz"), &tmp.path().join("out")).is_err(),
            "an archive that is not there cannot extract"
        );
    }
}
