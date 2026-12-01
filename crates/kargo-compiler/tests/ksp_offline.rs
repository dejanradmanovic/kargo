//! kargo#190: `--offline` has to stop the KSP release download too.
//!
//! Its own target because the switch is process-wide.

use kargo_util::net;

#[tokio::test]
async fn offline_refuses_to_provision_ksp() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = kargo_maven::cache::LocalCache::new(tmp.path());

    net::set_offline(true);
    let result = kargo_compiler::plugins::ksp::ensure_ksp_toolchain(&cache, &[], "2.3.0").await;
    net::set_offline(false);

    let err = result.expect_err("the archive comes from GitHub, which is the network");
    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("kargo::offline"),
        "an offline refusal, not a failed download: {rendered}"
    );
    assert!(rendered.contains("KSP"), "naming what is missing: {rendered}");
}
