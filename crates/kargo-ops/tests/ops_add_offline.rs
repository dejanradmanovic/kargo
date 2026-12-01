//! kargo#186: `--offline` has to refuse to discover a version rather than guess one.
//!
//! Its own target because the switch is process-wide, the same reason
//! `ops_fetch_offline.rs` and `ksp_offline.rs` have theirs.
//!
//! And **one** test rather than two: `net::set_offline` is a process-wide
//! `AtomicBool`, so two tests toggling it run as a race against each other.
//! Split in two, the one that restores the flag let the other reach the real
//! Maven Central for a version — which is both the opposite of what it
//! asserts and a request nobody asked for. The two halves belong in sequence
//! inside one test, with the flag set once.

use std::path::Path;

use kargo_ops::ops_add::{add_dependency, AddOptions};
use kargo_util::net;

fn options(spec: &str) -> AddOptions {
    AddOptions {
        spec: spec.to_string(),
        version: None,
        rename: None,
        dev: false,
        target: None,
        flavor: None,
    }
}

/// A manifest that cannot reach a real repository even if the offline guard
/// regresses.
///
/// `build_repos` appends the real Maven Central unless a configured URL
/// contains `repo.maven.apache.org`, so that substring sits on a dead local
/// port here. A regression then fails on a refused connection rather than
/// quietly querying Central.
fn manifest(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("Kargo.toml");
    std::fs::write(
        &path,
        "[package]\nname = \"test\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n\
         [repositories]\nunreachable = \"http://127.0.0.1:1/repo.maven.apache.org/maven2\"\n",
    )
    .expect("the temp dir is writable");
    path
}

#[tokio::test]
async fn offline_refuses_to_discover_a_version_but_still_adds_a_named_one() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let path = manifest(tmp.path());
    let before = std::fs::read_to_string(&path).expect("the fixture was written");

    net::set_offline(true);
    // Guessing would write a version into the manifest *and* the lockfile on
    // the strength of nothing.
    let refused = add_dependency(&path, &options("io.ktor:ktor-server-core-jvm")).await;
    // The refusal is about discovery, not about adding: an explicit version
    // needs no repository, so --offline has no reason to stop it.
    let allowed = add_dependency(&path, &options("com.example:lib:1.2.3")).await;
    net::set_offline(false);

    let err = refused.expect_err("the current version is only knowable from a repository");
    // The message, not the rendered diagnostic: miette hard-wraps the help to
    // the terminal width, so asserting on a long literal there would pass or
    // fail on the width rather than on the text.
    let message = err.to_string();
    assert!(
        message.contains("--offline"),
        "the message names the flag that made this impossible: {message}"
    );
    assert!(
        message.contains("io.ktor:ktor-server-core-jvm"),
        "and the coordinate it could not answer for: {message}"
    );
    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("<version>"),
        "the help shows the form that would have worked: {rendered}"
    );

    let added = allowed.expect("a named version needs nothing looked up");
    assert_eq!(added.coordinate, "com.example:lib:1.2.3");

    let after = std::fs::read_to_string(&path).expect("still there");
    assert!(
        after.contains("com.example:lib:1.2.3"),
        "the manifest edit itself is a local operation: {after}"
    );
    assert!(
        !after.contains("ktor-server-core-jvm"),
        "the refused add wrote nothing, and the allowed one did not carry it in: {after}"
    );
    assert!(before.len() < after.len(), "exactly one of the two adds landed");
}
