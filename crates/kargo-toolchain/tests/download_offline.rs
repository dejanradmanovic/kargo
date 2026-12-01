//! kargo#190: `--offline` has to stop the largest download Kargo makes.
//!
//! Its own target because the switch is process-wide: turning it on beside the
//! other download tests would turn it on for them.

use kargo_util::net;

#[tokio::test]
async fn offline_refuses_to_install_a_toolchain() {
    net::set_offline(true);

    let dest = std::path::Path::new("kotlin-compiler.zip");
    let err = kargo_toolchain::download::file("https://example.invalid/kotlin.zip", dest)
        .await
        .expect_err("a build told to stay offline must not start a compiler download");

    net::set_offline(false);

    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("kargo::offline"),
        "refused rather than attempted, so it is an offline refusal: {rendered}"
    );
    assert!(
        rendered.contains("toolchains"),
        "and it says where the toolchain would have come from: {rendered}"
    );
    assert!(!dest.exists(), "nothing may be written either");
}
