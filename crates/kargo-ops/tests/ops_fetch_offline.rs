//! kargo#190: under `--offline`, a cache miss names the coordinate and the
//! cache, not a connection.
//!
//! Its own target because the switch is process-wide, and because the point of
//! the test is that no repository is contacted — a mock server here would only
//! prove that one particular URL went unasked.

use kargo_ops::ops_fetch::{fetch, FetchOptions};
use kargo_util::net;

const MANIFEST: &str = r#"
[package]
name = "svc"
version = "0.1.0"
kotlin = "2.3.0"

[dependencies]
logback-classic = "ch.qos.logback:logback-classic:1.5.38"
"#;

#[tokio::test]
async fn an_empty_cache_offline_names_what_is_missing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    std::fs::write(tmp.path().join("Kargo.toml"), MANIFEST).expect("the temp dir is writable");

    net::set_offline(true);
    let result = fetch(tmp.path(), &FetchOptions::default()).await;
    net::set_offline(false);

    let err = result.expect_err("nothing is cached and the network is off limits");
    let rendered = format!("{err:?}");

    assert!(
        rendered.contains("logback-classic:1.5.38"),
        "the coordinate is the whole question when the cache is short: {rendered}"
    );
    // Both halves of the search, not just one. The store moved out of the
    // project in kargo#189, so asserting on `dependencies` alone would have
    // passed while the message named a directory the user cannot act on.
    assert!(
        rendered.contains(&kargo_maven::cache::shared_store().display().to_string()),
        "the machine-wide store is where a fetch would have written it: {rendered}"
    );
    assert!(
        rendered.contains("dependencies"),
        "and the project's own directory is still searched, so it is still named: {rendered}"
    );
    assert!(
        !rendered.contains("proxy settings"),
        "nothing was attempted, so the connection advice is wrong: {rendered}"
    );
}
