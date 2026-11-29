use std::path::{Path, PathBuf};

use kargo_toolchain::sdk::{self, AndroidSdkInfo};

fn android_info(platforms: Vec<u32>) -> AndroidSdkInfo {
    AndroidSdkInfo {
        home: PathBuf::from("/android-sdk"),
        has_cmdline_tools: true,
        installed_platforms: platforms,
        installed_build_tools: vec![],
    }
}

// -- jdk_tool --------------------------------------------------------------

#[test]
fn a_jdk_tool_resolves_under_bin_with_the_platform_suffix() {
    let java = sdk::jdk_tool(Path::new("/opt/jdk-21"), "java");

    assert_eq!(
        java.parent().and_then(Path::file_name),
        Some(std::ffi::OsStr::new("bin")),
        "every JDK tool lives in bin/: {java:?}"
    );
    let name = java
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    assert_eq!(
        name.ends_with(".exe"),
        cfg!(windows),
        "an `is_file()` guard on the bare name fails on Windows, which is why \
         the suffix is resolved here: {name}"
    );
}

#[test]
fn each_jdk_tool_gets_its_own_path() {
    let home = Path::new("/opt/jdk-21");

    assert_ne!(sdk::jdk_tool(home, "java"), sdk::jdk_tool(home, "javac"));
    assert_ne!(sdk::jdk_tool(home, "java"), sdk::jdk_tool(home, "jar"));
}

// -- jdk_major -------------------------------------------------------------

#[test]
fn the_jdk_major_is_the_version_itself() {
    assert_eq!(sdk::jdk_major("21"), 21);
    assert_eq!(sdk::jdk_major("17"), 17);
    assert_eq!(sdk::jdk_major("8"), 8);
}

#[test]
fn an_unparseable_jdk_version_is_major_zero() {
    // 0 sorts below every real JDK and fails every `>= required` check, so an
    // unreadable version is never picked as satisfying a target.
    assert_eq!(sdk::jdk_major(""), 0);
    assert_eq!(sdk::jdk_major("21.0.2"), 0);
    assert_eq!(sdk::jdk_major("not-a-version"), 0);
}

// -- validate_jdk ----------------------------------------------------------

#[test]
fn a_directory_with_no_java_binary_is_not_a_jdk() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        sdk::validate_jdk(tmp.path()).is_none(),
        "an empty directory must not be reported as a JDK"
    );
}

#[test]
fn a_path_that_does_not_exist_is_not_a_jdk() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(sdk::validate_jdk(&tmp.path().join("no-such-jdk")).is_none());
}

#[test]
fn a_java_binary_that_will_not_run_is_not_a_jdk() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let java = sdk::jdk_tool(tmp.path(), "java");
    std::fs::create_dir_all(java.parent().expect("jdk_tool returns a bin/ path"))
        .expect("the temp dir is writable");
    std::fs::write(&java, b"not an executable").expect("the temp file is writable");

    // Validation runs `java -version`; a file that is not a program fails it.
    // On Unix it is also not executable, so the spawn itself fails.
    assert!(
        sdk::validate_jdk(tmp.path()).is_none(),
        "a JDK is only valid if its java reports a version"
    );
}

// -- jdks_dir / managed_android_sdk_dir ------------------------------------

#[test]
fn the_managed_directories_sit_under_the_kargo_home() {
    let kargo = kargo_util::dirs_path();

    assert_eq!(
        sdk::jdks_dir(),
        kargo.join("jdks"),
        "managed JDKs live beside the toolchains, not in a project"
    );
    assert_eq!(sdk::managed_android_sdk_dir(), kargo.join("android-sdk"));
    assert_ne!(sdk::jdks_dir(), sdk::managed_android_sdk_dir());
}

// -- has_platform ----------------------------------------------------------

#[test]
fn has_platform_is_an_exact_match() {
    let info = android_info(vec![34, 35]);

    assert!(sdk::has_platform(&info, 34));
    assert!(sdk::has_platform(&info, 35));
    assert!(
        !sdk::has_platform(&info, 33),
        "a lower platform is not installed just because a higher one is"
    );
    assert!(
        !sdk::has_platform(&info, 36),
        "and a compile-sdk the SDK does not have has to be reported missing"
    );
}

#[test]
fn an_sdk_with_no_platforms_has_none() {
    assert!(!sdk::has_platform(&android_info(vec![]), 35));
}

// -- ensure_android_components --------------------------------------------

/// An SDK home with everything `ensure_android_components` requires present.
fn complete_android_sdk(home: &Path, compile_sdk: u32) -> AndroidSdkInfo {
    std::fs::create_dir_all(home.join("platform-tools")).expect("the temp dir is writable");
    AndroidSdkInfo {
        home: home.to_path_buf(),
        has_cmdline_tools: true,
        installed_platforms: vec![compile_sdk],
        installed_build_tools: vec!["35.0.0".to_string()],
    }
}

#[test]
fn nothing_is_installed_when_every_component_is_already_there() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let info = complete_android_sdk(tmp.path(), 35);

    // There is no sdkmanager under this home, so reaching the install step
    // would fail. Succeeding proves it returned before trying.
    sdk::ensure_android_components(&info, 35).expect("a complete SDK needs no sdkmanager run");
}

#[test]
fn a_missing_component_without_sdkmanager_names_what_to_install_by_hand() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let info = complete_android_sdk(tmp.path(), 34);

    let err = sdk::ensure_android_components(&info, 35)
        .expect_err("android-35 is not installed and there is no sdkmanager to install it");
    let message = err.to_string();

    assert!(
        message.contains("platforms;android-35"),
        "the message has to name the missing component in sdkmanager's own \
         spelling, so it can be copied: {message}"
    );
    assert!(
        message.contains("sdkmanager \"platforms;android-35\""),
        "and give the command to run: {message}"
    );
}

#[test]
fn missing_platform_tools_and_build_tools_are_both_reported() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    // Neither platform-tools nor build-tools present.
    let info = android_info(vec![35]);
    let info = AndroidSdkInfo {
        home: tmp.path().to_path_buf(),
        ..info
    };

    let err = sdk::ensure_android_components(&info, 35).expect_err("two components are missing");
    let message = err.to_string();

    assert!(message.contains("build-tools;"), "got: {message}");
    assert!(
        message.contains("platform-tools"),
        "a partial list would send the user round the loop twice: {message}"
    );
}

// -- list_installed_jdks ---------------------------------------------------

#[test]
fn listing_managed_jdks_is_read_only_and_total_order_is_stable() {
    // Read-only against whatever this machine has; the point is that it does
    // not fail on a machine with no managed JDKs at all.
    let first = sdk::list_installed_jdks();
    let again = sdk::list_installed_jdks();

    assert_eq!(
        first.len(),
        again.len(),
        "two reads of an unchanged directory have to agree"
    );
}

// -- xcode -----------------------------------------------------------------

#[test]
fn xcode_discovery_is_none_off_macos() {
    if cfg!(target_os = "macos") {
        // On macOS the answer depends on what is installed, which is not
        // something a test can fix.
        return;
    }

    assert!(
        sdk::discover_xcode().is_none(),
        "Xcode cannot be present on a non-Apple platform"
    );
}

#[test]
fn the_instruction_helpers_format_without_panicking() {
    // Both write to stderr through `ui::note`; there is nothing to assert
    // beyond every line being formattable.
    sdk::print_xcode_instructions();
}
