//! One download has to serve every checkout on the machine.
//!
//! One test relocates `KARGO_HOME`, deliberately the only one: an environment
//! variable belongs to the process, so a second test setting it would race
//! that one. Its own target for the same reason. Anything that does not need
//! the store relocated takes a cache of its own instead.

use std::collections::HashSet;

use kargo_core::dependency::AAR_PACKAGING;
use kargo_maven::cache::{self, LocalCache};

const GROUP: &str = "io.ktor";
const ARTIFACT: &str = "ktor-server-netty-jvm";
const VERSION: &str = "3.6.2";

#[test]
fn the_store_is_machine_wide_and_a_project_is_only_an_overlay() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let home = tmp.path();
    std::env::set_var("KARGO_HOME", home);

    assert!(
        cache::shared_store().starts_with(home),
        "KARGO_HOME relocates everything Kargo keeps, artifacts included: {}",
        cache::shared_store().display()
    );

    // One checkout fetches a jar.
    LocalCache::shared(&home.join("first"))
        .put_jar(GROUP, ARTIFACT, VERSION, None, b"netty")
        .expect("the store is writable");

    // A different checkout, nothing cached under it, same machine. This is the
    // bug: every artifact used to be stored per project, so this second
    // project went back to the network for a jar already on disk.
    let second = LocalCache::shared(&home.join("second"));
    let found = second
        .get_jar(GROUP, ARTIFACT, VERSION, None)
        .expect("the machine-wide store is what a second project reads");

    assert!(
        found.starts_with(cache::shared_store()),
        "the jar has to come from the store, not a copy under the project: {}",
        found.display()
    );
    assert!(
        second.has_artifact(GROUP, ARTIFACT, VERSION),
        "and the second project must not be told to download it again"
    );

    // A project that carries its own artifacts is still read from: that is
    // what the sample projects ship and what a CI cache restores into the
    // workspace, and neither may start re-downloading.
    let vendored = home.join("vendored");
    LocalCache::new(&vendored)
        .put_jar(GROUP, "logback-classic", "1.5.38", None, b"logback")
        .expect("the project directory is writable");

    let overlaid = LocalCache::shared(&vendored)
        .get_jar(GROUP, "logback-classic", "1.5.38", None)
        .expect("an overlay is searched when the store comes up short");
    assert!(
        overlaid.starts_with(&vendored),
        "the overlay's copy is the one that answers: {}",
        overlaid.display()
    );

    // A fetch in the second checkout resolves none of what the first one put
    // there, and may not take it away on that basis: the keep set belongs to
    // one project and the store belongs to the machine.
    assert_eq!(
        second.prune(&HashSet::new()),
        0,
        "pruning a machine-wide store is refused, not merely counted as nothing"
    );
    assert!(
        second.has_artifact(GROUP, ARTIFACT, VERSION),
        "and the jar another checkout is reading is still there"
    );

    an_overlaid_aar_is_expanded_into_the_store(&vendored);
}

/// An `.aar` has to be expanded before a compiler can read it, and an overlay
/// is searched and never written to -- so an archive found in one is expanded
/// into the store instead of beside itself.
///
/// Called from the test above rather than being one of its own, because it
/// needs the same relocated `KARGO_HOME`.
fn an_overlaid_aar_is_expanded_into_the_store(vendored: &std::path::Path) {
    LocalCache::new(vendored)
        .put_artifact("androidx.appcompat", "appcompat", "1.7.0", AAR_PACKAGING, &aar_bytes())
        .expect("the project directory is writable");

    let expanded = LocalCache::shared(vendored)
        .unpack_aar("androidx.appcompat", "appcompat", "1.7.0")
        .expect("the overlay's archive unpacks")
        .expect("the archive is in the overlay");

    assert!(
        expanded.root.starts_with(cache::shared_store()),
        "the expansion must land in the store, not in the directory a lookup \
         promised not to write to: {}",
        expanded.root.display()
    );
    assert!(
        expanded.classes.is_some(),
        "and it holds the classes.jar a compile classpath needs"
    );
}

/// An `.aar` holding only the entry a compile classpath reads.
fn aar_bytes() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file("classes.jar", zip::write::SimpleFileOptions::default())
        .expect("an entry");
    std::io::Write::write_all(&mut writer, b"not really a jar").expect("the entry is writable");
    writer.finish().expect("the archive closes").into_inner()
}

/// An artifact arrives whole or not at all.
///
/// The store is machine-wide now, so two checkouts can be downloading the same
/// jar at the same moment. A plain write would let the loser read a prefix of
/// one -- a corrupt jar in a cache whose whole promise is that a verified
/// artifact is never fetched again.
#[test]
fn an_artifact_lands_whole_and_leaves_no_temporary_behind() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = LocalCache::from_root(tmp.path().to_path_buf());

    let path = cache
        .put_jar(GROUP, ARTIFACT, VERSION, None, b"first")
        .expect("the cache is writable");
    let replaced = cache
        .put_jar(GROUP, ARTIFACT, VERSION, None, b"second write, longer")
        .expect("storing over an artifact already there is allowed");

    assert_eq!(path, replaced, "the artifact keeps its coordinate's path");
    assert_eq!(
        std::fs::read(&replaced).expect("the jar is readable"),
        b"second write, longer",
        "the second write is the one on disk, whole"
    );

    let leftovers: Vec<_> = std::fs::read_dir(replaced.parent().expect("the jar is in a directory"))
        .expect("the artifact directory is readable")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp-"))
        .collect();

    assert!(
        leftovers.is_empty(),
        "the temporary a write renames from is not left in the cache: {leftovers:?}"
    );
}
