//! Android archives: the `.aar` an Android library publishes in place of a jar.

use std::fs;
use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

pub use kargo_core::dependency::AAR_PACKAGING as PACKAGING;

/// An expanded `.aar`, with the paths a build reads out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    /// The directory the archive was expanded into.
    pub root: PathBuf,
    /// `classes.jar`, the only part that goes on a compile classpath.
    pub classes: Option<PathBuf>,
    /// `res/`, the library's own resources.
    pub res: Option<PathBuf>,
    /// `AndroidManifest.xml`.
    pub manifest: Option<PathBuf>,
    /// `R.txt`, the resource symbols the library declared.
    pub r_txt: Option<PathBuf>,
    /// `proguard.txt`, the consumer rules.
    pub proguard: Option<PathBuf>,
}

impl Unpacked {
    /// Read an already-expanded `.aar`, or `None` if `root` is not a directory.
    pub fn read(root: &Path) -> Option<Self> {
        if !root.is_dir() {
            return None;
        }

        let file = |name: &str| {
            let path = root.join(name);
            path.is_file().then_some(path)
        };
        let res = root.join("res");

        Some(Self {
            root: root.to_path_buf(),
            classes: file("classes.jar"),
            res: res.is_dir().then_some(res),
            manifest: file("AndroidManifest.xml"),
            r_txt: file("R.txt"),
            proguard: file("proguard.txt"),
        })
    }
}

/// Expand `archive` into `dest`, or report what is already there.
///
/// # Errors
///
/// `KargoError::Io` if `dest` cannot be written, and `KargoError::Fs` if the
/// archive cannot be read or holds an entry whose path escapes it.
pub fn unpack(archive: &Path, dest: &Path) -> miette::Result<Unpacked> {
    if let Some(already) = Unpacked::read(dest) {
        return Ok(already);
    }

    let staging = staging_dir(dest)?;
    expand(archive, staging.path())?;
    land(staging, dest);

    Unpacked::read(dest).ok_or_else(|| {
        KargoError::Fs {
            message: format!("{} was unpacked but is not there", dest.display()),
        }
        .into()
    })
}

/// The directory an `.aar` is expanded into: `foo-1.0.aar` into `foo-1.0-aar/`.
pub fn dir_beside(archive: &Path) -> PathBuf {
    let stem = archive.file_stem().unwrap_or_default().to_string_lossy();
    let parent = archive.parent().unwrap_or(Path::new("."));
    parent.join(format!("{stem}-aar"))
}

fn staging_dir(dest: &Path) -> miette::Result<tempfile::TempDir> {
    let parent = dest.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(KargoError::Io)?;
    tempfile::tempdir_in(parent).map_err(|e| KargoError::Io(e).into())
}

// Losing the rename race is not a failure: whoever won it expanded the same
// immutable archive.
fn land(staging: tempfile::TempDir, dest: &Path) {
    let staged = staging.keep();
    if fs::rename(&staged, dest).is_err() {
        if let Err(e) = fs::remove_dir_all(&staged) {
            tracing::debug!("could not remove the staged archive at {}: {e}", staged.display());
        }
    }
}

fn expand(archive: &Path, dest: &Path) -> miette::Result<()> {
    let file = fs::File::open(archive).map_err(KargoError::Io)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| fs_error(archive, &format!("not a readable archive: {e}")))?;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| fs_error(archive, &format!("unreadable entry: {e}")))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(fs_error(archive, "holds an entry whose path escapes the archive").into());
        };

        let path = dest.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(KargoError::Io)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(KargoError::Io)?;
        }
        let mut out = fs::File::create(&path).map_err(KargoError::Io)?;
        std::io::copy(&mut entry, &mut out).map_err(KargoError::Io)?;
    }

    Ok(())
}

fn fs_error(archive: &Path, message: &str) -> KargoError {
    KargoError::Fs {
        message: format!("{}: {message}", archive.display()),
    }
}
