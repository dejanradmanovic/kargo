//! `kargo self update`'s release lookup, served from a mock GitHub API.
//!
//! The version comparison and the asset selection decide whether the running
//! binary gets replaced, so they are worth covering directly rather than only
//! through the version string they print.

use kargo_ops::ops_self_update::{check_for_update_from, UpdateCheck};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The release asset name for the platform the test is running on, which is
/// what `platform_asset_name` will look for.
fn platform_asset() -> String {
    let os = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(target_os = "windows") {
        "pc-windows-msvc"
    } else {
        "unknown-linux-gnu"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let ext = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("kargo-{arch}-{os}.{ext}")
}

fn asset_json(name: &str) -> String {
    format!(r#"{{"name":"{name}","browser_download_url":"https://example.test/{name}"}}"#)
}

async fn serve_release(server: &MockServer, tag: &str, assets: &[String]) {
    let body = format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, assets.join(","));
    Mock::given(method("GET"))
        .and(path("/repos/dejanradmanovic/kargo/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_newer_release_is_offered_with_its_platform_asset() {
    let server = MockServer::start().await;
    let asset = platform_asset();
    serve_release(
        &server,
        "v9.9.9",
        &[asset_json(&asset), asset_json("sha256sums.txt")],
    )
    .await;

    let check = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect("a reachable release endpoint");

    match check {
        UpdateCheck::Available(info) => {
            assert_eq!(info.latest.to_string(), "9.9.9");
            assert_eq!(info.current.to_string(), "0.3.0");
            assert_eq!(
                info.asset_name, asset,
                "the asset for this platform is the one to download"
            );
            assert_eq!(
                info.checksums_url.as_deref(),
                Some("https://example.test/sha256sums.txt"),
                "the checksum file is what `apply_update` verifies against"
            );
        }
        UpdateCheck::UpToDate(v) => panic!("9.9.9 is newer than {v}"),
    }
}

#[tokio::test]
async fn the_running_version_being_current_reports_up_to_date() {
    let server = MockServer::start().await;
    serve_release(&server, "v1.0.0", &[asset_json(&platform_asset())]).await;

    let check = check_for_update_from(&server.uri(), "1.0.0")
        .await
        .expect("a reachable release endpoint");

    match check {
        UpdateCheck::UpToDate(v) => assert_eq!(v.to_string(), "1.0.0"),
        UpdateCheck::Available(info) => panic!("1.0.0 is not newer than itself: {info:?}"),
    }
}

#[tokio::test]
async fn a_running_version_newer_than_the_release_reports_up_to_date() {
    let server = MockServer::start().await;
    serve_release(&server, "v1.0.0", &[asset_json(&platform_asset())]).await;

    let check = check_for_update_from(&server.uri(), "2.0.0")
        .await
        .expect("a reachable release endpoint");

    assert!(
        matches!(check, UpdateCheck::UpToDate(_)),
        "a development build ahead of the last release must not be downgraded"
    );
}

#[tokio::test]
async fn a_leading_v_on_the_running_version_is_tolerated() {
    let server = MockServer::start().await;
    serve_release(&server, "v1.0.0", &[asset_json(&platform_asset())]).await;

    let check = check_for_update_from(&server.uri(), "v1.0.0")
        .await
        .expect("the prefix is stripped from both sides");

    assert!(matches!(check, UpdateCheck::UpToDate(_)));
}

#[tokio::test]
async fn a_release_with_no_checksums_asset_still_offers_the_update() {
    let server = MockServer::start().await;
    serve_release(&server, "v9.9.9", &[asset_json(&platform_asset())]).await;

    let check = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect("a reachable release endpoint");

    match check {
        UpdateCheck::Available(info) => assert_eq!(
            info.checksums_url, None,
            "the refusal belongs to apply_update, which has the message for it"
        ),
        UpdateCheck::UpToDate(v) => panic!("9.9.9 is newer than {v}"),
    }
}

#[tokio::test]
async fn a_release_without_an_asset_for_this_platform_lists_what_it_has() {
    let server = MockServer::start().await;
    serve_release(
        &server,
        "v9.9.9",
        &[asset_json("kargo-sparc-unknown-solaris.tar.gz")],
    )
    .await;

    let err = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect_err("there is nothing installable here");

    let msg = err.to_string();
    assert!(
        msg.contains("kargo-sparc-unknown-solaris.tar.gz"),
        "listing the available assets is what makes a packaging mistake findable: {msg}"
    );
    assert!(
        msg.contains(&platform_asset()),
        "the message should also say what it was looking for: {msg}"
    );
}

#[tokio::test]
async fn an_unparseable_release_tag_is_reported_as_such() {
    let server = MockServer::start().await;
    serve_release(&server, "nightly", &[asset_json(&platform_asset())]).await;

    let err = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect_err("`nightly` is not a version");

    assert!(
        err.to_string().contains("nightly"),
        "the offending tag belongs in the message: {err}"
    );
}

#[tokio::test]
async fn an_unparseable_running_version_is_reported_before_any_request() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let err = check_for_update_from(&server.uri(), "not-a-version")
        .await
        .expect_err("the running version is parsed first");

    assert!(
        err.to_string().contains("not-a-version"),
        "the message names the version it could not read: {err}"
    );
    // `expect(0)` is the assertion: there is no point asking GitHub anything
    // when the answer cannot be compared against.
}

#[tokio::test]
async fn no_release_at_all_suggests_creating_one() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let err = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect_err("a repository with no releases cannot be updated from");

    let msg = err.to_string();
    assert!(
        msg.contains("No releases found"),
        "a 404 here means the repository has no releases, not that the URL is wrong: {msg}"
    );
}

#[tokio::test]
async fn an_api_error_status_is_reported_with_the_url() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let err = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect_err("a 403 is a failure");

    let msg = err.to_string();
    assert!(
        msg.contains("403") && msg.contains("releases/latest"),
        "a rate-limited or blocked API should say so and where: {msg}"
    );
}

#[tokio::test]
async fn an_unparseable_api_response_is_reported() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;

    let err = check_for_update_from(&server.uri(), "0.3.0")
        .await
        .expect_err("a 200 carrying nonsense is not a release");

    assert!(
        err.to_string().contains("parse"),
        "the message should say the response could not be read: {err}"
    );
}

#[tokio::test]
async fn an_unreachable_api_is_reported() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("an ephemeral port");
        listener.local_addr().expect("the bound address").port()
    };

    let err = check_for_update_from(&format!("http://127.0.0.1:{port}"), "0.3.0")
        .await
        .expect_err("there is nothing listening");

    assert!(
        err.to_string().contains("Failed to reach GitHub"),
        "being offline is reported as being offline: {err}"
    );
}
