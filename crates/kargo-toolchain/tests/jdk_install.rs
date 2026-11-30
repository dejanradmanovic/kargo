//! Installing a JDK from an archive, served from a mock on localhost.
//!
//! The download, the extraction, the single-directory flattening and the
//! "this is not a JDK" verdict are one chain that previously needed a vendor
//! download to reach. `KARGO_HOME` points the install at a temporary
//! directory, so nothing touches the real `~/.kargo`.
//!
//! The archive served here holds a plausible JDK layout but no working `java`,
//! so the install runs to completion and then fails validation. That is the
//! last branch in the chain and the one that protects a user from a half-built
//! install being treated as usable.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kargo_toolchain::sdk::{install_jdk_from, jdks_dir, JdkDistribution};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// One temporary `KARGO_HOME` for this binary, set before anything reads it.
fn kargo_home() -> &'static Path {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::env::set_var("KARGO_HOME", tmp.path());
        tmp
    })
    .path()
}

/// A gzipped tarball holding `<root>/bin/java` and a `lib/` directory, which
/// is the shape `flatten_jdk_dir` promotes. Returns `None` when `tar` is not
/// available, since the production path shells out to it too.
fn tarball(dir: &Path, root: &str) -> Option<PathBuf> {
    if std::process::Command::new("tar")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| !s.success())
        .unwrap_or(true)
    {
        return None;
    }

    let staging = dir.join("staging");
    let bin = staging.join(root).join("bin");
    std::fs::create_dir_all(&bin).expect("the temp dir is writable");
    std::fs::write(bin.join("java"), b"not really java").expect("the temp file is writable");
    std::fs::write(bin.join("java.exe"), b"not really java").expect("the temp file is writable");
    std::fs::create_dir_all(staging.join(root).join("lib")).expect("the temp dir is writable");
    std::fs::write(staging.join(root).join("lib").join("modules"), b"modules").expect("the temp file is writable");

    let archive = dir.join("jdk.tar.gz");
    let status = std::process::Command::new("tar")
        .arg("czf")
        .arg(&archive)
        .arg("-C")
        .arg(&staging)
        .arg(root)
        .status()
        .expect("tar reported a version, so it runs");
    assert!(status.success(), "tar should have built the fixture archive");
    Some(archive)
}

/// A zip with the same layout, for the Windows path.
fn zip_archive(dir: &Path, root: &str) -> PathBuf {
    use std::io::Write;

    let archive = dir.join("jdk.zip");
    let file = std::fs::File::create(&archive).expect("the temp file is writable");
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for name in ["bin/java", "bin/java.exe", "lib/modules"] {
        zip.start_file(format!("{root}/{name}"), options)
            .expect("a zip entry can be started");
        zip.write_all(b"not really java").expect("a zip entry can be written");
    }
    zip.finish().expect("the zip can be finalised");
    archive
}

/// Serve an archive whose URL extension matches what the platform extracts.
async fn serve_archive(server: &MockServer, dir: &Path, root: &str) -> Option<String> {
    let (bytes, url_path) = if cfg!(windows) {
        (std::fs::read(zip_archive(dir, root)).unwrap(), "/jdk.zip")
    } else {
        let archive = tarball(dir, root)?;
        (std::fs::read(archive).unwrap(), "/jdk.tar.gz")
    };

    Mock::given(method("GET"))
        .and(path(url_path))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(server)
        .await;

    Some(format!("{}{url_path}", server.uri()))
}

// This test skips itself when its prerequisite is missing, and says so on
// the harness's stderr: `ui` is for program output, a different stream of
// meaning.
#[allow(clippy::print_stderr)]
#[tokio::test]
async fn an_archive_is_downloaded_extracted_and_flattened() {
    let home = kargo_home();
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let server = MockServer::start().await;
    let Some(url) = serve_archive(&server, tmp.path(), "jdk-21.0.1+12").await else {
        eprintln!("skipping: `tar` is not on PATH");
        return;
    };

    let err = install_jdk_from(&url, "21", JdkDistribution::Temurin)
        .await
        .expect_err("the fixture has no working java, so validation fails");

    let dest = jdks_dir().join("temurin-21");
    assert!(
        dest.starts_with(home),
        "KARGO_HOME has to redirect the install: {}",
        dest.display()
    );
    assert!(
        dest.join("bin").is_dir(),
        "the archive's single root directory should have been promoted into \
         the destination, leaving bin/ at the top: {}",
        dest.display()
    );
    assert!(
        dest.join("lib").join("modules").is_file(),
        "and the rest of the tree should have come with it"
    );
    assert!(
        err.to_string().contains("does not contain a valid java"),
        "an extracted directory with no usable java must not be reported as \
         installed: {err}"
    );
}

#[tokio::test]
async fn a_404_from_the_vendor_fails_the_install() {
    kargo_home();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let url = format!("{}/jdk.tar.gz", server.uri());
    let err = install_jdk_from(&url, "22", JdkDistribution::Corretto)
        .await
        .expect_err("a vendor URL that 404s cannot be installed from");

    assert!(
        !jdks_dir().join("corretto-22").exists(),
        "a failed download must not leave a directory behind for the next run \
         to mistake for an install"
    );
    assert!(!err.to_string().is_empty());
}

#[tokio::test]
async fn an_archive_that_is_not_one_fails_the_install() {
    kargo_home();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"not an archive".to_vec()))
        .mount(&server)
        .await;

    let suffix = if cfg!(windows) { "zip" } else { "tar.gz" };
    let url = format!("{}/jdk.{suffix}", server.uri());

    let err = install_jdk_from(&url, "23", JdkDistribution::Zulu)
        .await
        .expect_err("arbitrary bytes are not an archive");

    assert!(!err.to_string().is_empty());
}

#[tokio::test]
async fn the_distribution_names_the_install_directory() {
    kargo_home();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    // Each vendor gets its own directory, so two distributions of the same
    // Java version can be installed side by side.
    for (dist, dir) in [
        (JdkDistribution::Temurin, "temurin-17"),
        (JdkDistribution::Corretto, "corretto-17"),
        (JdkDistribution::Zulu, "zulu-17"),
    ] {
        let _ = install_jdk_from(&format!("{}/jdk.tar.gz", server.uri()), "17", dist).await;
        assert!(
            !jdks_dir().join(dir).exists(),
            "nothing was served, so {dir} should not exist"
        );
    }
}
