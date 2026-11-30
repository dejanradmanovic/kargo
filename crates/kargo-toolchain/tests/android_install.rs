//! Installing the Android SDK command-line tools from a mock archive.
//!
//! The download, the extraction and the wrapper-directory flattening are one
//! chain that previously needed Google's CDN to reach. `KARGO_HOME` points the
//! install at a temporary directory.
//!
//! Most of the archives served here ship no `sdkmanager`, so the install
//! takes the "manual setup may be required" branch rather than shelling out
//! to a tool that is not there -- the branch a user with a partial download
//! actually hits. One test ships a fake one and checks what it is asked for.

use std::path::Path;
use std::sync::OnceLock;

use kargo_toolchain::sdk::{install_android_sdk_from, managed_android_sdk_dir};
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

/// `KARGO_HOME` is process-wide, so every test in this binary installs into the
/// same managed SDK directory. They would otherwise read each other's
/// half-extracted state -- one asserting the wrapper directory is gone while
/// another is still unpacking it.
///
/// A `tokio` mutex rather than a `std` one: the guard is held across the
/// install's `await`, which a blocking guard must not be.
async fn exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    kargo_home();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(())).lock().await
}

/// Remove the managed SDK so each test starts from nothing.
fn reset_sdk() {
    let dir = managed_android_sdk_dir();
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("the temp SDK directory is removable");
    }
}

/// One file to put in a test archive.
struct Entry<'a> {
    path: &'a str,
    /// The mode the extraction is expected to carry across, which is what
    /// makes an unpacked tool runnable.
    mode: u32,
    body: &'a [u8],
}

fn zip_of(entries: &[Entry<'_>]) -> Vec<u8> {
    use std::io::Write;

    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        for entry in entries {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(entry.mode);
            zip.start_file(entry.path, options).expect("a zip entry can be started");
            zip.write_all(entry.body).expect("a zip entry can be written");
        }
        zip.finish().expect("the zip can be finalised");
    }
    buffer.into_inner()
}

/// Google ships the tools inside a `cmdline-tools/` wrapper directory, which
/// the install has to flatten away. `entries` are paths relative to that
/// wrapper.
fn cmdline_tools_zip(entries: &[&str]) -> Vec<u8> {
    let wrapped: Vec<String> = entries.iter().map(|entry| format!("cmdline-tools/{entry}")).collect();
    zip_of(
        &wrapped
            .iter()
            .map(|path| Entry {
                path,
                mode: 0o644,
                body: b"tool",
            })
            .collect::<Vec<_>>(),
    )
}

async fn serve_zip(server: &MockServer, bytes: Vec<u8>) -> String {
    Mock::given(method("GET"))
        .and(path("/cmdline-tools.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
        .mount(server)
        .await;
    format!("{}/cmdline-tools.zip", server.uri())
}

#[tokio::test]
async fn the_tools_are_extracted_and_the_wrapper_directory_is_flattened() {
    let _guard = exclusive().await;
    let home = kargo_home();
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(
        &server,
        cmdline_tools_zip(&["bin/sdkmanager-placeholder", "lib/tools.jar", "NOTICE.txt"]),
    )
    .await;

    let info = install_android_sdk_from(&url, 34)
        .await
        .expect("a served archive installs");

    let latest = managed_android_sdk_dir().join("cmdline-tools").join("latest");
    assert!(
        latest.starts_with(home),
        "KARGO_HOME has to redirect the install: {}",
        latest.display()
    );
    assert!(
        latest.join("bin").is_dir() && latest.join("lib").join("tools.jar").is_file(),
        "the archive's `cmdline-tools/` wrapper has to be flattened away, or \
         every tool path gains a level: {}",
        latest.display()
    );
    assert!(
        !latest.join("cmdline-tools").exists(),
        "the wrapper directory itself should be gone"
    );
    assert!(
        info.has_cmdline_tools,
        "the inventory should see what was just installed"
    );
    assert_eq!(
        info.home,
        managed_android_sdk_dir(),
        "the reported home is the managed directory"
    );
}

#[tokio::test]
async fn an_install_with_no_sdkmanager_reports_no_platforms() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(&server, cmdline_tools_zip(&["NOTICE.txt"])).await;

    let info = install_android_sdk_from(&url, 34)
        .await
        .expect("the install completes without sdkmanager");

    assert!(
        info.installed_platforms.is_empty(),
        "nothing installed the platform, so none should be reported: {:?}",
        info.installed_platforms
    );
    assert!(
        info.installed_build_tools.is_empty(),
        "and no build-tools either: {:?}",
        info.installed_build_tools
    );
}

#[tokio::test]
async fn a_404_fails_the_install() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let err = install_android_sdk_from(&format!("{}/cmdline-tools.zip", server.uri()), 34)
        .await
        .expect_err("a URL that 404s cannot be installed from");

    assert!(!err.to_string().is_empty());
}

#[tokio::test]
async fn an_archive_that_is_not_a_zip_fails_the_install() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(&server, b"not a zip".to_vec()).await;

    let err = install_android_sdk_from(&url, 34)
        .await
        .expect_err("arbitrary bytes are not an archive");

    assert!(!err.to_string().is_empty());
}

#[tokio::test]
async fn a_second_install_over_an_existing_one_keeps_what_is_there() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(&server, cmdline_tools_zip(&["lib/tools.jar"])).await;

    install_android_sdk_from(&url, 34).await.expect("the first install");

    // A file the archive does not carry, standing in for a component installed
    // by a previous sdkmanager run.
    let latest = managed_android_sdk_dir().join("cmdline-tools").join("latest");
    std::fs::write(latest.join("kept.txt"), "previously installed").expect("the temp file is writable");

    install_android_sdk_from(&url, 34)
        .await
        .expect("re-installing over an existing SDK");

    assert!(
        latest.join("kept.txt").is_file(),
        "re-running the install must not wipe components already there"
    );
}

/// The prompt falls back to an error rather than a download when stdin is not
/// a terminal, which is what CI and any piped invocation get. Guarded on that:
/// run from an interactive shell this would block on the prompt, and a test
/// that hangs on a developer's machine is worse than an uncovered line.
// This test skips itself when its prerequisite is missing, and says so on
// the harness's stderr: `ui` is for program output, a different stream of
// meaning.
#[allow(clippy::print_stderr)]
#[tokio::test]
async fn the_install_prompt_refuses_to_guess_non_interactively() {
    use std::io::IsTerminal;

    if std::io::stdin().is_terminal() {
        eprintln!("skipping: stdin is a terminal, so the prompt would block");
        return;
    }

    let _guard = exclusive().await;
    reset_sdk();

    let err = kargo_toolchain::sdk::prompt_and_install_android_sdk(34)
        .await
        .expect_err("with no way to ask, there is no safe default to pick");

    assert!(
        err.to_string().contains("non-interactively"),
        "the message has to say why it stopped, or a CI failure reads as a \
         missing SDK rather than a missing answer: {err}"
    );
    assert!(
        !managed_android_sdk_dir().join("cmdline-tools").exists(),
        "nothing should have been downloaded"
    );
}

#[tokio::test]
async fn an_archive_without_the_wrapper_directory_installs_as_it_is() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(
        &server,
        // Not `sdkmanager`: naming it that would have the install try to run
        // a file this test did not make executable.
        zip_of(&[Entry {
            path: "bin/avdmanager",
            mode: 0o644,
            body: b"tool",
        }]),
    )
    .await;

    install_android_sdk_from(&url, 34).await.expect("the install succeeds");

    assert!(
        managed_android_sdk_dir()
            .join("cmdline-tools")
            .join("latest")
            .join("bin")
            .join("avdmanager")
            .is_file(),
        "an archive that ships no wrapper directory has nothing to flatten, and must install as it is"
    );
}

/// Unix only: the fake tool is a shell script, and its executable bit is what
/// makes it one. The Windows path looks for `sdkmanager.bat`, and the "not
/// found" branch it takes is what every other test here covers.
#[cfg(unix)]
#[tokio::test]
async fn the_install_asks_sdkmanager_for_the_licenses_and_the_packages() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let script = b"#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$ANDROID_HOME/sdkmanager.log\"\n";
    let url = serve_zip(
        &server,
        zip_of(&[Entry {
            path: "cmdline-tools/bin/sdkmanager",
            mode: 0o755,
            body: script,
        }]),
    )
    .await;

    install_android_sdk_from(&url, 34)
        .await
        .expect("the install runs the tool it just unpacked");

    let log = std::fs::read_to_string(managed_android_sdk_dir().join("sdkmanager.log"))
        .expect("the fake sdkmanager records every call it is given");
    assert!(
        log.contains("--licenses"),
        "sdkmanager refuses to install a package until its licenses are accepted: {log}"
    );
    assert!(
        log.contains("platforms;android-34"),
        "the platform installed has to be the compile SDK the caller asked for: {log}"
    );
    assert!(
        log.contains("build-tools;"),
        "aapt2 and d8 come from build-tools, so a build needs it: {log}"
    );
    assert!(
        log.contains("platform-tools"),
        "adb comes from platform-tools, so running on a device needs it: {log}"
    );
}

/// Unix only, for the same reason as the test above: the tool is a script,
/// and whether it can run at all is a permission bit.
#[cfg(unix)]
#[tokio::test]
async fn a_sdkmanager_that_cannot_be_executed_fails_the_install() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(
        &server,
        zip_of(&[Entry {
            path: "cmdline-tools/bin/sdkmanager",
            mode: 0o644,
            body: b"#!/bin/sh\nexit 0\n",
        }]),
    )
    .await;

    let err = install_android_sdk_from(&url, 34)
        .await
        .expect_err("a tool that is there but will not run is a failure, not a warning");

    assert!(
        format!("{err:?}").contains("sdkmanager"),
        "the message has to name the tool that would not run, or there is nothing to fix: {err:?}"
    );
}

/// Unix only, for the same reason as the tests above.
#[cfg(unix)]
#[tokio::test]
async fn a_sdkmanager_that_exits_non_zero_warns_and_leaves_the_sdk_usable() {
    let _guard = exclusive().await;
    reset_sdk();
    let server = MockServer::start().await;
    let url = serve_zip(
        &server,
        zip_of(&[Entry {
            path: "cmdline-tools/bin/sdkmanager",
            mode: 0o755,
            body: b"#!/bin/sh\nexit 1\n",
        }]),
    )
    .await;

    let info = install_android_sdk_from(&url, 34)
        .await
        .expect("a package that will not install still leaves the tools that did");

    assert!(
        info.has_cmdline_tools,
        "the command-line tools are installed before any package is, and they stay"
    );
    assert!(
        info.installed_platforms.is_empty(),
        "no package installed, so the inventory has no platform to report"
    );
}
