//! kargo#189: one download has to serve every checkout on the machine.
//!
//! One test, deliberately: it points `KARGO_HOME` at a temporary directory,
//! and an environment variable belongs to the process, so a second test
//! setting it would race this one. Its own target for the same reason.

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
}
