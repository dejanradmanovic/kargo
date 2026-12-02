//! Android SDK discovery, installation, and component management.

use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;

use dialoguer::Select;
use kargo_util::errors::KargoError;

use crate::download;
use kargo_util::ui;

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
            return Some(inventory_android_sdk(&dir));
        }
    }
    None
}

fn inventory_android_sdk(home: &Path) -> AndroidSdkInfo {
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

/// Ensure the required compile-sdk platform (and build-tools) are installed.
///
/// If the platform is missing and `sdkmanager` is available, installs it
/// automatically (accepting licenses). Returns an error only if installation
/// fails.
///
/// # Errors
///
/// `KargoError::Toolchain` if `sdkmanager` ran and failed. A missing
/// `sdkmanager` is a warning, since the SDK root is in place and the user can
/// finish by hand.
pub fn ensure_android_components(info: &AndroidSdkInfo, compile_sdk: u32) -> miette::Result<()> {
    let mut missing: Vec<String> = Vec::new();

    if !info.installed_platforms.contains(&compile_sdk) {
        missing.push(format!("platforms;android-{compile_sdk}"));
    }
    if info.installed_build_tools.is_empty() {
        missing.push(format!("build-tools;{DEFAULT_BUILD_TOOLS_VERSION}"));
    }
    if !info.home.join("platform-tools").is_dir() {
        missing.push("platform-tools".to_string());
    }

    if missing.is_empty() {
        return Ok(());
    }

    let sdkmanager = sdkmanager_path(&info.home);
    if !sdkmanager.exists() {
        return Err(KargoError::Toolchain {
            message: format!(
                "Android SDK at {} is missing: {}.\n  \
                 sdkmanager not found — install components manually:\n    \
                 sdkmanager {}",
                info.home.display(),
                missing.join(", "),
                missing.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(" "),
            ),
        }
        .into());
    }

    ui::status("Installing", &format!("Android SDK components: {}", missing.join(", ")));

    accept_licenses(&sdkmanager, &info.home);

    let args: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
    let status = Command::new(&sdkmanager)
        .args(&args)
        .env("ANDROID_HOME", &info.home)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| KargoError::Toolchain {
            message: format!("sdkmanager failed: {e}"),
        })?;

    if !status.success() {
        return Err(KargoError::Toolchain {
            message: format!("sdkmanager failed to install: {}", missing.join(", ")),
        }
        .into());
    }

    ui::note("Android SDK components installed");
    Ok(())
}

/// Prompt the user for Android SDK installation when it's missing.
///
/// Without a terminal to prompt on, the automatic install is taken.
///
/// # Errors
///
/// `KargoError::Toolchain` if the user chose the manual route, which leaves
/// nothing installed, and whatever [`install_android_sdk`] reports otherwise.
pub async fn prompt_and_install_android_sdk(compile_sdk: u32) -> miette::Result<AndroidSdkInfo> {
    let labels = ["Install automatically (recommended)", "Show me what to do manually"];

    let selection = if std::io::stdin().is_terminal() {
        Select::new()
            .with_prompt("  Android SDK not found. What would you like to do?")
            .items(&labels)
            .default(0)
            .interact()
            .map_err(|e| KargoError::Toolchain {
                message: format!("could not read the Android SDK install prompt: {e}"),
            })?
    } else {
        ui::note("Android SDK not found (non-interactive, skipping)");
        return Err(KargoError::Toolchain {
            message: "Android SDK not found and running non-interactively".to_string(),
        }
        .into());
    };

    if selection == 1 {
        print_android_sdk_instructions(compile_sdk);
        return Err(KargoError::Toolchain {
            message: "Android SDK installation deferred to user".to_string(),
        }
        .into());
    }

    install_android_sdk(compile_sdk).await
}

/// Download command-line tools and use sdkmanager to install required components.
///
/// # Errors
///
/// `KargoError::Toolchain` if this platform has no command-line tools build,
/// and whatever [`install_android_sdk_from`] reports.
pub async fn install_android_sdk(compile_sdk: u32) -> miette::Result<AndroidSdkInfo> {
    let url = android_cmdline_tools_url()?;
    install_android_sdk_from(&url, compile_sdk).await
}

/// [`install_android_sdk`] from a given command-line tools URL.
///
/// The URL is a parameter rather than being derived inside, so the download,
/// the extraction and the wrapper-directory flattening can be driven against a
/// local server.
///
/// # Errors
///
/// `KargoError::Io` if the SDK directory cannot be created, and
/// `KargoError::Network` or `KargoError::Toolchain` if the tools cannot be
/// downloaded or unpacked.
pub async fn install_android_sdk_from(cmdline_url: &str, compile_sdk: u32) -> miette::Result<AndroidSdkInfo> {
    let sdk_home = managed_android_sdk_dir();
    kargo_util::fs::ensure_dir(&sdk_home).map_err(KargoError::Io)?;

    ui::status("Installing", "Android SDK");
    unpack_cmdline_tools(cmdline_url, &sdk_home).await?;
    install_packages(&sdk_home, compile_sdk)?;

    ui::status("Installed", &format!("Android SDK at {}", sdk_home.display()));
    Ok(inventory_android_sdk(&sdk_home))
}

async fn unpack_cmdline_tools(cmdline_url: &str, sdk_home: &Path) -> miette::Result<()> {
    let tmp_dir = tempfile::tempdir().map_err(KargoError::Io)?;
    let zip_path = tmp_dir.path().join("cmdline-tools.zip");
    download::file(cmdline_url, &zip_path).await?;

    let dest = sdk_home.join("cmdline-tools").join("latest");
    kargo_util::fs::ensure_dir(&dest).map_err(KargoError::Io)?;
    super::extract_zip_to(&zip_path, &dest)?;
    flatten_wrapper_dir(&dest)
}

// Without this the tools land at `cmdline-tools/latest/cmdline-tools/bin`, one
// level deeper than everything reading `ANDROID_HOME` looks for them.
fn flatten_wrapper_dir(dest: &Path) -> miette::Result<()> {
    let inner = dest.join("cmdline-tools");
    if !inner.is_dir() {
        return Ok(());
    }

    for entry in fs::read_dir(&inner).map_err(KargoError::Io)? {
        let entry = entry.map_err(KargoError::Io)?;
        let target = dest.join(entry.file_name());
        if !target.exists() {
            fs::rename(entry.path(), target).map_err(KargoError::Io)?;
        }
    }

    if let Err(e) = fs::remove_dir_all(&inner) {
        tracing::warn!(
            "Failed to remove Android SDK cmdline-tools inner directory {}: {e}",
            inner.display()
        );
    }
    Ok(())
}

// A missing `sdkmanager` is a warning rather than an error: the SDK root is in
// place and a user can finish the setup by hand.
fn install_packages(sdk_home: &Path, compile_sdk: u32) -> miette::Result<()> {
    let sdkmanager = sdkmanager_path(sdk_home);
    if !sdkmanager.exists() {
        ui::status_warn(
            "Warning",
            &format!(
                "sdkmanager not found at {}; manual setup may be required",
                sdkmanager.display()
            ),
        );
        return Ok(());
    }

    ui::note("accepting Android SDK licenses");
    accept_licenses(&sdkmanager, sdk_home);

    ui::status(
        "Installing",
        &format!("platform android-{compile_sdk}, build-tools, platform-tools"),
    );
    let status = Command::new(&sdkmanager)
        .args([
            &format!("platforms;android-{compile_sdk}"),
            &format!("build-tools;{DEFAULT_BUILD_TOOLS_VERSION}"),
            "platform-tools",
        ])
        .env("ANDROID_HOME", sdk_home)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| KargoError::Toolchain {
            message: format!("sdkmanager failed: {e}"),
        })?;

    if !status.success() {
        ui::status_warn("Warning", "sdkmanager exited with a non-zero status");
    }
    Ok(())
}

fn sdkmanager_path(sdk_home: &Path) -> PathBuf {
    let bin = if cfg!(windows) { "sdkmanager.bat" } else { "sdkmanager" };
    sdk_home.join("cmdline-tools").join("latest").join("bin").join(bin)
}

fn accept_licenses(sdkmanager: &Path, sdk_home: &Path) {
    let _ = Command::new(sdkmanager)
        .arg("--licenses")
        .env("ANDROID_HOME", sdk_home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .and_then(|mut child| {
            if let Some(ref mut stdin) = child.stdin {
                for _ in 0..20 {
                    let _ = std::io::Write::write_all(stdin, b"y\n");
                }
            }
            child.wait()
        });
}

fn android_cmdline_tools_url() -> miette::Result<String> {
    let os = if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "windows") {
        "win"
    } else {
        return Err(KargoError::Toolchain {
            message: "Unsupported OS for Android SDK download".to_string(),
        }
        .into());
    };

    Ok(format!(
        "https://dl.google.com/android/repository/commandlinetools-{os}-11076708_latest.zip"
    ))
}

fn print_android_sdk_instructions(compile_sdk: u32) {
    ui::blank();
    for line in android_sdk_instructions(compile_sdk) {
        ui::note(&line);
    }
    ui::blank();
}

// The last line is the one worth getting right: it names the platform the
// project compiles against and the build-tools version Kargo expects, so a user
// who pastes it ends up with the components the build will look for.
fn android_sdk_instructions(compile_sdk: u32) -> Vec<String> {
    vec![
        "To install the Android SDK manually:".to_string(),
        "  1. Download command-line tools from https://developer.android.com/studio#command-tools".to_string(),
        "  2. Extract to a directory (e.g. ~/Android/Sdk/)".to_string(),
        "  3. Set ANDROID_HOME to that directory".to_string(),
        "  4. Run:".to_string(),
        format!(
            "       sdkmanager \"platforms;android-{compile_sdk}\" \"build-tools;{DEFAULT_BUILD_TOOLS_VERSION}\" \"platform-tools\""
        ),
    ]
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .map(PathBuf::from)
}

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

        let info = inventory_android_sdk(tmp.path());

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

        let info = inventory_android_sdk(tmp.path());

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

        let info = inventory_android_sdk(tmp.path());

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

        let info = inventory_android_sdk(tmp.path());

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
            inventory_android_sdk(tmp.path()).has_cmdline_tools,
            "a freshly unpacked cmdline-tools has no platforms yet"
        );
    }

    #[test]
    fn the_sdkmanager_sits_under_cmdline_tools_latest_bin() {
        let path = sdkmanager_path(Path::new("/android-sdk"));

        assert!(
            path.ends_with(
                Path::new("cmdline-tools")
                    .join("latest")
                    .join("bin")
                    .join(if cfg!(windows) { "sdkmanager.bat" } else { "sdkmanager" })
            ),
            "the layout is what the Android cmdline-tools zip unpacks to: {path:?}"
        );
    }

    #[test]
    fn the_sdkmanager_takes_the_platform_launcher_suffix() {
        let name = sdkmanager_path(Path::new("/sdk"))
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();

        assert_eq!(
            name.ends_with(".bat"),
            cfg!(windows),
            "only the Windows tools ship a .bat wrapper, got `{name}`"
        );
    }

    #[test]
    fn the_cmdline_tools_url_names_this_platform() {
        let Ok(url) = android_cmdline_tools_url() else {
            // An unsupported OS is a legitimate error with no URL to check.
            return;
        };

        assert!(
            url.starts_with("https://dl.google.com/android/repository/"),
            "got: {url}"
        );
        assert!(url.ends_with(".zip"), "got: {url}");
        let expected_os = if cfg!(target_os = "macos") {
            "mac"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            "win"
        };
        assert!(
            url.contains(&format!("commandlinetools-{expected_os}-")),
            "Google names the archive per platform, and the wrong one would \
             download tools that cannot run: {url}"
        );
    }

    #[test]
    fn the_instructions_end_with_a_runnable_sdkmanager_line() {
        let steps = android_sdk_instructions(34);

        let command = steps.last().expect("the steps end with the command to run");
        assert!(
            command.contains("\"platforms;android-34\""),
            "the line has to install the platform the project compiles against: {command}"
        );
        assert!(
            command.contains(&format!("\"build-tools;{DEFAULT_BUILD_TOOLS_VERSION}\"")),
            "a user who pastes this must end up with the build-tools Kargo looks for: {command}"
        );
    }
}
