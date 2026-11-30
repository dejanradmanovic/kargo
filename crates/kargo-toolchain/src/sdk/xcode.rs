//! Xcode / Apple SDK detection.

use kargo_util::ui;
use std::path::PathBuf;

/// Information about a discovered Xcode installation.
#[derive(Debug, Clone)]
pub struct XcodeInfo {
    /// The active SDK path, as `xcrun --show-sdk-path` reports it.
    pub sdk_path: PathBuf,
    /// The Xcode version, when `xcodebuild -version` could be read.
    pub version: Option<String>,
}

/// Discover Xcode on macOS.
pub fn discover_xcode() -> Option<XcodeInfo> {
    #[cfg(not(target_os = "macos"))]
    {
        None
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        let sdk_output = Command::new("xcrun").args(["--show-sdk-path"]).output().ok()?;

        if !sdk_output.status.success() {
            return None;
        }

        let sdk_path = PathBuf::from(String::from_utf8_lossy(&sdk_output.stdout).trim().to_string());

        let version = Command::new("xcodebuild")
            .arg("-version")
            .output()
            .ok()
            .and_then(|out| {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                s.lines()
                    .next()
                    .and_then(|line| line.strip_prefix("Xcode "))
                    .map(|v| v.trim().to_string())
            });

        Some(XcodeInfo { sdk_path, version })
    }
}

/// Print instructions for installing Xcode.
pub fn print_xcode_instructions() {
    ui::blank();
    ui::note("Xcode is required for iOS/macOS targets.");
    ui::note("Install options:");
    ui::note("  - Full Xcode: download from the Mac App Store");
    ui::note("  - Command-line tools only: xcode-select --install");
    ui::note("  - Downloads: https://developer.apple.com/download/all/");
    ui::blank();
}
