//! Caching an Android library: storing the `.aar`, expanding it, and finding
//! it again.

use std::io::Write;
use std::path::Path;

use kargo_core::dependency::AAR_PACKAGING;
use kargo_maven::cache::LocalCache;

const GROUP: &str = "androidx.appcompat";
const ARTIFACT: &str = "appcompat";
const VERSION: &str = "1.7.0";

/// The bytes of an archive shaped like a real AndroidX library.
fn archive_bytes() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        ("AndroidManifest.xml", &b"<manifest/>"[..]),
        ("classes.jar", &b"not really a jar"[..]),
        ("R.txt", &b"int string app_name 0x0"[..]),
    ] {
        writer.start_file(name, options).expect("an entry");
        writer.write_all(bytes).expect("the entry is writable");
    }
    writer.finish().expect("the archive closes").into_inner()
}

fn store_archive(cache: &LocalCache) {
    cache
        .put_artifact(GROUP, ARTIFACT, VERSION, AAR_PACKAGING, &archive_bytes())
        .expect("the cache is writable");
}

/// A cache whose store is `root`, with nothing layered over it.
fn cache_in(root: &Path) -> LocalCache {
    LocalCache::from_root(root.to_path_buf())
}

#[test]
fn an_aar_is_stored_under_its_own_extension() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());

    store_archive(&cache);

    assert_eq!(
        cache.get_artifact(GROUP, ARTIFACT, VERSION, AAR_PACKAGING),
        Some(cache.artifact_dir(GROUP, ARTIFACT, VERSION).join("appcompat-1.7.0.aar")),
        "the cache mirrors the repository layout, where an Android library is an `.aar`"
    );
    assert!(
        cache.get_jar(GROUP, ARTIFACT, VERSION, None).is_none(),
        "an Android library publishes no jar, and looking for one must not find the archive"
    );
}

/// The lookup every build does: an `.aar` in the cache has to report as
/// present, or a fetch re-downloads it on every run.
#[test]
fn an_aar_counts_as_a_cached_artifact() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());

    assert!(!cache.has_artifact(GROUP, ARTIFACT, VERSION), "nothing is cached yet");
    store_archive(&cache);
    assert!(
        cache.has_artifact(GROUP, ARTIFACT, VERSION),
        "an `--offline` build has what it needs, so it must not be told it is missing"
    );
}

#[test]
fn unpacking_a_cached_aar_yields_the_classes_jar() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    store_archive(&cache);

    let unpacked = cache
        .unpack_aar(GROUP, ARTIFACT, VERSION)
        .expect("the archive unpacks")
        .expect("the archive is cached");

    assert_eq!(
        unpacked.classes,
        Some(unpacked.root.join("classes.jar")),
        "this path is what goes on the compile classpath"
    );
    assert_eq!(
        unpacked.root.parent(),
        Some(cache.artifact_dir(GROUP, ARTIFACT, VERSION).as_path()),
        "the expansion stays inside the version directory, which is what the cache prunes"
    );
}

#[test]
fn a_coordinate_with_no_cached_aar_unpacks_to_nothing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        cache_in(tmp.path())
            .unpack_aar(GROUP, ARTIFACT, VERSION)
            .expect("an uncached coordinate is not an error")
            .is_none(),
        "that is the state before a fetch, not a failure"
    );
}

#[test]
fn an_unpacked_aar_is_found_again_without_unpacking_it_twice() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    store_archive(&cache);

    let unpacked = cache.unpack_aar(GROUP, ARTIFACT, VERSION).expect("unpacks");

    assert_eq!(
        cache.get_aar(GROUP, ARTIFACT, VERSION),
        unpacked,
        "a warm cache reads the expansion off disk rather than opening the archive"
    );
}

#[test]
fn an_unreadable_aar_is_an_error_rather_than_a_silent_miss() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache_in(tmp.path());
    cache
        .put_artifact(GROUP, ARTIFACT, VERSION, AAR_PACKAGING, b"a truncated download")
        .expect("the cache is writable");

    assert!(
        cache.unpack_aar(GROUP, ARTIFACT, VERSION).is_err(),
        "the archive is there and cannot be read, which is not the same as not being there"
    );
}
