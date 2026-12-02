//! Android SDK discovery and the inventory a build reads off it.
//!
//! Installing what the inventory finds missing lives in [`install`].

mod install;

pub use install::{
    ensure_android_components, install_android_sdk, install_android_sdk_from, prompt_and_install_android_sdk,
};

use std::fs;
use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

/// Android build-tools revision installed alongside the compile-sdk platform.
///
/// Kept in step with `kargo_core::defaults::DEFAULT_ANDROID_COMPILE_SDK`
/// (kargo-toolchain does not depend on kargo-core, so the value is mirrored
/// here rather than imported).
pub const DEFAULT_BUILD_TOOLS_VERSION: &str = "36.1.0";

/// Information about a discovered Android SDK.
#[derive(Debug, Clone)]
pub struct AndroidSdkInfo {
    /// The SDK root, which is what `ANDROID_HOME` points at.
    pub home: PathBuf,
    /// Whether `cmdline-tools/latest` is there. Without it nothing further
    /// can be installed, so an SDK missing them needs manual setup.
    pub has_cmdline_tools: bool,
    /// The API levels installed, e.g. `[34, 35]`. A build needs the one its
    /// `compile-sdk` names.
    pub installed_platforms: Vec<u32>,
    /// The build-tools versions installed, which supply `aapt2` and `d8`.
    pub installed_build_tools: Vec<String>,
}

/// Root for Kargo-managed Android SDK.
pub fn managed_android_sdk_dir() -> PathBuf {
    kargo_util::dirs_path().join("android-sdk")
}

/// Discover an installed Android SDK and inventory its components.
pub fn discover_android_sdk() -> Option<AndroidSdkInfo> {
    let candidates: Vec<PathBuf> = [
        std::env::var("ANDROID_HOME").ok().map(PathBuf::from),
        std::env::var("ANDROID_SDK_ROOT").ok().map(PathBuf::from),
        Some(managed_android_sdk_dir()),
        dirs_home().map(|h| h.join("Android/Sdk")),
        dirs_home().map(|h| h.join("Library/Android/sdk")),
    ]
    .into_iter()
    .flatten()
    .collect();

    for dir in candidates {
        if dir.is_dir() {
            return Some(inventory(&dir));
        }
    }
    None
}

pub(super) fn inventory(home: &Path) -> AndroidSdkInfo {
    let has_cmdline = home.join("cmdline-tools").is_dir();

    let mut installed_platforms: Vec<u32> = fs::read_dir(home.join("platforms"))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = e.ok()?.file_name().to_string_lossy().to_string();
            name.strip_prefix("android-")?.parse().ok()
        })
        .collect();
    installed_platforms.sort();

    let mut installed_build_tools: Vec<String> = fs::read_dir(home.join("build-tools"))
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().to_string()))
        .collect();
    installed_build_tools.sort();

    AndroidSdkInfo {
        home: home.to_path_buf(),
        has_cmdline_tools: has_cmdline,
        installed_platforms,
        installed_build_tools,
    }
}

/// Check if the Android SDK has the required compile-sdk platform installed.
pub fn has_platform(info: &AndroidSdkInfo, compile_sdk: u32) -> bool {
    info.installed_platforms.contains(&compile_sdk)
}

/// The installed platform a build compiles against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// The API level, which `compile-sdk` names.
    pub api: u32,
    /// `platforms/android-<api>/android.jar`: the classes the platform
    /// provides, which every `android.*` import resolves against.
    pub jar: PathBuf,
}

/// The platform JAR for an API level, whether or not it is installed.
pub fn platform_jar(home: &Path, compile_sdk: u32) -> PathBuf {
    home.join("platforms")
        .join(format!("android-{compile_sdk}"))
        .join("android.jar")
}

/// The platform a build needs, or an error naming what to install.
///
/// Checked here rather than left to the compiler: without `android.jar` on the
/// classpath every `android.*` import fails, and a hundred unresolved-reference
/// diagnostics do not say that a platform is missing or which one.
///
/// # Errors
///
/// `KargoError::Toolchain` naming the platform and the command that installs
/// it, when the SDK has no `android.jar` for this API level.
pub fn require_platform(info: &AndroidSdkInfo, compile_sdk: u32) -> miette::Result<Platform> {
    let jar = platform_jar(&info.home, compile_sdk);
    if !jar.is_file() {
        return Err(missing_platform(info, compile_sdk).into());
    }
    Ok(Platform { api: compile_sdk, jar })
}

// Names what is installed as well as what is wanted: having 35 when the
// project asks for 36 is the common case, and "android-36 is missing" alone
// reads as an empty SDK.
fn missing_platform(info: &AndroidSdkInfo, compile_sdk: u32) -> KargoError {
    let installed = match info.installed_platforms.is_empty() {
        true => "none".to_string(),
        false => info
            .installed_platforms
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    };

    KargoError::Toolchain {
        message: format!(
            "No android.jar for compile-sdk {compile_sdk} in the Android SDK at {}.\n  \
             Platforms installed: {installed}.\n  \
             Install it with: kargo toolchain install --android {compile_sdk}",
            info.home.display(),
        ),
    }
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .map(PathBuf::from)
}

// `inventory` and `missing_platform` are what the tests reach, and neither is
// public: the inventory is `pub(super)` so `install` can re-read an SDK it has
// just populated, and the error builder is private.
#[cfg(test)]
mod tests {
    use super::*;

    /// Build an SDK fixture tree: platform directories, build-tools
    /// directories, and optionally `cmdline-tools`.
    fn sdk_tree(home: &Path, platforms: &[&str], build_tools: &[&str], cmdline: bool) {
        for p in platforms {
            fs::create_dir_all(home.join("platforms").join(p)).expect("writable");
        }
        for b in build_tools {
            fs::create_dir_all(home.join("build-tools").join(b)).expect("writable");
        }
        if cmdline {
            fs::create_dir_all(home.join("cmdline-tools").join("latest")).expect("writable");
        }
    }

    #[test]
    fn the_inventory_reads_platforms_and_build_tools_off_disk() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        sdk_tree(tmp.path(), &["android-34", "android-35"], &["34.0.0", "35.0.0"], true);

        let info = inventory(tmp.path());

        assert_eq!(info.home, tmp.path());
        assert_eq!(info.installed_platforms, vec![34, 35]);
        assert_eq!(
            info.installed_build_tools,
            vec!["34.0.0".to_string(), "35.0.0".to_string()]
        );
        assert!(info.has_cmdline_tools);
    }

    #[test]
    fn the_inventory_sorts_platforms_numerically() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        // Directory order is arbitrary, and `android-9` sorts after `android-35`
        // as a string, so only a numeric sort gives a usable list.
        sdk_tree(tmp.path(), &["android-35", "android-9", "android-34"], &[], false);

        let info = inventory(tmp.path());

        assert_eq!(
            info.installed_platforms,
            vec![9, 34, 35],
            "`has_platform` and the summary both read this list"
        );
    }

    #[test]
    fn the_inventory_ignores_directories_that_are_not_platforms() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        sdk_tree(
            tmp.path(),
            &["android-35", "android-UpsideDownCake", "sources", "android-"],
            &[],
            false,
        );

        let info = inventory(tmp.path());

        assert_eq!(
            info.installed_platforms,
            vec![35],
            "a preview platform has no numeric level, and `sources` is not a \
             platform at all"
        );
    }

    #[test]
    fn an_sdk_with_no_components_inventories_as_empty() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let info = inventory(tmp.path());

        assert!(
            info.installed_platforms.is_empty() && info.installed_build_tools.is_empty(),
            "an unreadable platforms/ directory is an empty inventory, not a failure"
        );
        assert!(
            !info.has_cmdline_tools,
            "without cmdline-tools there is no sdkmanager to install with"
        );
    }

    #[test]
    fn cmdline_tools_are_detected_on_their_own() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        sdk_tree(tmp.path(), &[], &[], true);

        assert!(
            inventory(tmp.path()).has_cmdline_tools,
            "a freshly unpacked cmdline-tools has no platforms yet"
        );
    }
}
