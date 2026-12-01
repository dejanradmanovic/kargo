//! `--offline` at the download layer: nothing may leave the process.
//!
//! Its own target because the switch is process-wide, the way
//! `kargo-util/tests/ui_quiet.rs` is: turning it on beside the other download
//! tests would turn it on for them too.
//!
//! The assertion that matters is not the error — it is that the mock server
//! recorded no request at all. A test that only checked the message would pass
//! for an implementation that asked the network first and reported the refusal
//! afterwards (kargo#190).

use kargo_core::manifest::RepositoryEntry;
use kargo_maven::download::{self, build_client};
use kargo_maven::repository::Repository;
use kargo_util::net;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn offline_refuses_a_download_without_opening_a_connection() {
    let server = MockServer::start().await;
    // Mounted deliberately: the artifact is there for the taking, so a request
    // that went out would succeed and the test would pass for the wrong reason.
    Mock::given(method("GET"))
        .and(path("/there.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"jar".to_vec()))
        .mount(&server)
        .await;

    let repo = Repository::from_entry("mock", &RepositoryEntry::Url(server.uri()));
    let url = format!("{}/there.jar", server.uri());

    net::set_offline(true);
    let err = download::bytes(&build_client().expect("a client"), &repo, &url)
        .await
        .expect_err("the flag forbids the request");
    net::set_offline(false);

    let requests = server
        .received_requests()
        .await
        .expect("the mock server records what it was asked for");
    assert!(
        requests.is_empty(),
        "a request left the process under --offline: {:?}",
        requests.iter().map(|r| r.url.to_string()).collect::<Vec<_>>()
    );

    let rendered = format!("{err:?}");
    assert!(
        rendered.contains("there.jar"),
        "the refusal names what was wanted: {rendered}"
    );
    assert!(
        rendered.contains("kargo::offline"),
        "and is an offline refusal, not a network failure, since nothing was \
         attempted: {rendered}"
    );
}
