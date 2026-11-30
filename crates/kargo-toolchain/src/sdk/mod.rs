//! SDK detection and installation: JDK, Android SDK, Xcode.
//!
//! The archive extraction helpers here are shared by the `jdk` and
//! `android` submodules, which both unpack a vendor download.

mod android;
mod jdk;
mod xcode;

pub use android::*;
pub use jdk::*;
pub use xcode::*;

use std::fs;
use std::path::Path;
use std::process::Command;

use kargo_util::errors::KargoError;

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
            let mode = entry.unix_mode();
            write_entry(&mut entry, &out_path, mode)?;
        }
    }
    Ok(())
}

/// Write one file entry, with its parent directories and its mode.
fn write_entry(entry: &mut impl std::io::Read, out_path: &Path, unix_mode: Option<u32>) -> miette::Result<()> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(KargoError::Io)?;
    }

    let mut out = fs::File::create(out_path).map_err(KargoError::Io)?;
    std::io::copy(entry, &mut out).map_err(|e| KargoError::Toolchain {
        message: format!("Extract error: {e}"),
    })?;

    restore_mode(out_path, unix_mode);
    Ok(())
}

/// Carry the entry's permission bits across, which is what leaves an
/// extracted `sdkmanager` executable.
#[cfg(unix)]
fn restore_mode(out_path: &Path, unix_mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;

    if let Some(mode) = unix_mode {
        if let Err(e) = fs::set_permissions(out_path, fs::Permissions::from_mode(mode)) {
            tracing::warn!("Failed to set permissions on {}: {e}", out_path.display());
        }
    }
}

/// Windows has no permission bits for an archive to carry.
#[cfg(not(unix))]
fn restore_mode(_out_path: &Path, _unix_mode: Option<u32>) {}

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
        write_zip_with(path, entries, zip::write::SimpleFileOptions::default());
    }

    fn write_zip_with(path: &Path, entries: &[(&str, &[u8])], options: zip::write::SimpleFileOptions) {
        use std::io::Write;
        let file = fs::File::create(path).expect("the temp file is writable");
        let mut writer = zip::ZipWriter::new(file);
        for (name, contents) in entries {
            writer.start_file(*name, options).expect("a zip entry can be started");
            writer.write_all(contents).expect("a zip entry is writable");
        }
        writer.finish().expect("the zip can be finalised");
    }

    #[test]
    fn extracting_an_entry_whose_bytes_are_corrupt_fails() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let zip_path = tmp.path().join("corrupt.zip");
        // Stored, not deflated, so the payload is in the file verbatim and a
        // test can rewrite one byte of it.
        write_zip_with(
            &zip_path,
            &[("tool.txt", b"original contents")],
            zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        );

        // Leave the header's checksum describing what the payload used to be,
        // which is what a truncated download looks like.
        let mut bytes = fs::read(&zip_path).expect("the zip was just written");
        let at = bytes
            .windows(8)
            .position(|window| window == b"original")
            .expect("a small entry is stored verbatim");
        bytes[at] = b'X';
        fs::write(&zip_path, &bytes).expect("the temp dir is writable");

        let err = extract_zip_to(&zip_path, &tmp.path().join("out"))
            .expect_err("an entry that does not match its checksum cannot be extracted");

        assert!(
            err.to_string().contains("Extract error"),
            "the message has to name the extraction, not the archive it opened fine: {err}"
        );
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
