//! Unpacking an `.aar`, and reading back what came out of it.

use std::io::Write;
use std::path::{Path, PathBuf};

use kargo_maven::aar::{self, Unpacked};

/// Write a zip at `path` holding the given `(name, bytes)` entries.
///
/// A directory entry is one whose name ends in `/`, which is how a real `.aar`
/// carries an empty `res/`.
fn zip_at(path: &Path, entries: &[(&str, &[u8])]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
    }
    let file = std::fs::File::create(path).expect("the temp file is writable");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();

    for (name, bytes) in entries {
        if name.ends_with('/') {
            writer.add_directory(*name, options).expect("a directory entry");
            continue;
        }
        writer.start_file(*name, options).expect("a file entry");
        writer.write_all(bytes).expect("the entry is writable");
    }
    writer.finish().expect("the archive closes");
}

/// An archive shaped like a real AndroidX library: classes, resources, a
/// manifest, the resource symbols and the consumer rules.
fn library_aar(path: &Path) {
    zip_at(
        path,
        &[
            ("AndroidManifest.xml", b"<manifest/>"),
            ("classes.jar", b"not really a jar"),
            ("res/values/strings.xml", b"<resources/>"),
            ("R.txt", b"int string app_name 0x0"),
            ("proguard.txt", b"-keep class **"),
        ],
    );
}

fn unpack(tmp: &Path) -> Unpacked {
    let archive = tmp.join("appcompat-1.7.0.aar");
    library_aar(&archive);
    aar::unpack(&archive, &aar::dir_beside(&archive)).expect("the archive unpacks")
}

#[test]
fn unpacking_exposes_every_part_a_build_needs() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let unpacked = unpack(tmp.path());

    assert_eq!(
        unpacked.classes,
        Some(unpacked.root.join("classes.jar")),
        "classes.jar is the only part a compiler can read, so the classpath points at it"
    );
    assert_eq!(
        (unpacked.res, unpacked.manifest),
        (
            Some(unpacked.root.join("res")),
            Some(unpacked.root.join("AndroidManifest.xml"))
        ),
        "resource compilation and manifest merging read these two"
    );
    assert_eq!(
        (unpacked.r_txt, unpacked.proguard),
        (
            Some(unpacked.root.join("R.txt")),
            Some(unpacked.root.join("proguard.txt"))
        ),
        "the resource symbols and the consumer rules are kept rather than discarded"
    );
}

#[test]
fn the_unpacked_directory_sits_beside_the_archive() {
    let archive = PathBuf::from("/cache/androidx/appcompat/1.7.0/appcompat-1.7.0.aar");

    assert_eq!(
        aar::dir_beside(&archive),
        archive.with_file_name("appcompat-1.7.0-aar"),
        "the archive and what came out of it stay in the one version directory the \
         cache prunes and the lockfile records"
    );
}

#[test]
fn a_version_with_dots_keeps_all_of_them_in_the_directory_name() {
    assert_eq!(
        aar::dir_beside(Path::new("/c/core-ktx-1.13.1.aar")),
        Path::new("/c/core-ktx-1.13.1-aar"),
        "only the `.aar` extension is stripped; the dots in the version are part of the name"
    );
}

#[test]
fn unpacking_twice_is_the_same_answer() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let archive = tmp.path().join("appcompat-1.7.0.aar");
    library_aar(&archive);
    let dest = aar::dir_beside(&archive);

    let first = aar::unpack(&archive, &dest).expect("the archive unpacks");
    let second = aar::unpack(&archive, &dest).expect("an already-unpacked archive is not an error");

    assert_eq!(
        first, second,
        "one coordinate is one immutable archive, so a second unpack has nothing to do"
    );
}

#[test]
fn a_resource_only_library_unpacks_without_a_classes_jar() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let archive = tmp.path().join("theme-1.0.0.aar");
    zip_at(
        &archive,
        &[
            ("AndroidManifest.xml", b"<manifest/>"),
            ("res/values/colors.xml", b"<r/>"),
        ],
    );

    let unpacked = aar::unpack(&archive, &aar::dir_beside(&archive)).expect("the archive unpacks");

    assert!(
        unpacked.classes.is_none(),
        "the format allows a library with no compiled code, and that is not a failure"
    );
    assert!(unpacked.res.is_some(), "what it does publish is still there");
}

#[test]
fn an_archive_that_is_not_a_zip_is_reported_against_its_path() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let archive = tmp.path().join("broken-1.0.0.aar");
    std::fs::write(&archive, b"this is not a zip").expect("the temp file is writable");

    let err = aar::unpack(&archive, &aar::dir_beside(&archive)).expect_err("a truncated download is not an archive");

    assert!(
        err.to_string().contains("broken-1.0.0.aar"),
        "the message has to name the file to open: {err}"
    );
}

#[test]
fn an_entry_whose_path_escapes_the_archive_is_rejected() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let archive = tmp.path().join("evil-1.0.0.aar");
    zip_at(&archive, &[("../../escaped.jar", b"payload")]);

    let err = aar::unpack(&archive, &aar::dir_beside(&archive)).expect_err("an escaping entry is refused");

    assert!(
        err.to_string().contains("escapes"),
        "rewriting the path would write outside the cache, so it is rejected: {err}"
    );
    assert!(
        !tmp.path().parent().is_some_and(|p| p.join("escaped.jar").exists()),
        "and nothing landed outside the destination"
    );
}

#[test]
fn a_directory_that_was_never_unpacked_reads_as_nothing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        Unpacked::read(&tmp.path().join("never-unpacked-aar")).is_none(),
        "`None` is what tells a caller to unpack; an empty `Unpacked` would read as a \
         library that publishes nothing"
    );
}
