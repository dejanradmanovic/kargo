//! Self-management operations: info, clean, update.

use std::fs;

use miette::Result;

use kargo_core::config::GlobalConfig;
use kargo_toolchain::install;
use kargo_toolchain::sdk;
use kargo_util::fs::dir_size;
use kargo_util::ui;

use crate::ops_self_update::{self, UpdateCheck};

/// `self info` is a report in full, so every line is stdout.
// #131 baseline, not a reviewed exception: delete with the refactor.
#[allow(clippy::too_many_lines)]
pub fn cmd_info(pkg_version: &str) -> Result<()> {
    ui::data(&format!("Kargo {pkg_version}"));
    ui::data("");

    let config_path = GlobalConfig::default_path();
    ui::data(&format!(
        "  Config:         {} {}",
        config_path.display(),
        if config_path.is_file() {
            "(exists)"
        } else {
            "(not created)"
        }
    ));

    let cache_dir = kargo_util::dirs_path().join("cache");
    let cache_size = dir_size(&cache_dir);
    ui::data(&format!(
        "  Cache:          {} ({})",
        cache_dir.display(),
        format_bytes(cache_size)
    ));

    let toolchains = install::list_installed();
    let default = install::get_default();
    ui::data(&format!("  Toolchains:     {} installed", toolchains.len()));
    if let Some(ref d) = default {
        ui::data(&format!("  Default Kotlin: {d}"));
    }
    for v in &toolchains {
        let marker = if Some(v) == default.as_ref() { " *" } else { "" };
        ui::data(&format!("    - {v}{marker}"));
    }

    let jdks = sdk::list_installed_jdks();
    if !jdks.is_empty() {
        ui::data(&format!("  Managed JDKs:   {} installed", jdks.len()));
        for jdk in &jdks {
            ui::data(&format!("    - JDK {} at {}", jdk.version, jdk.home.display()));
        }
    }

    let config = match GlobalConfig::load() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("Failed to load global config, using defaults: {e}");
            GlobalConfig::default()
        }
    };
    if let Some(jdk) = sdk::discover_jdk(config.toolchain.jdk.as_deref()) {
        ui::data(&format!("  System JDK:     {} at {}", jdk.version, jdk.home.display()));
    }

    if let Some(android) = sdk::discover_android_sdk() {
        let platforms: Vec<String> = android
            .installed_platforms
            .iter()
            .map(|p| format!("android-{p}"))
            .collect();
        ui::data(&format!("  Android SDK:    {}", android.home.display()));
        if !platforms.is_empty() {
            ui::data(&format!("    Platforms:    {}", platforms.join(", ")));
        }
        if !android.installed_build_tools.is_empty() {
            ui::data(&format!(
                "    Build tools: {}",
                android.installed_build_tools.join(", ")
            ));
        }
    }

    if let Some(xcode) = sdk::discover_xcode() {
        let ver = xcode.version.as_deref().unwrap_or("unknown");
        ui::data(&format!("  Xcode:          {} ({})", xcode.sdk_path.display(), ver));
    }

    Ok(())
}

/// `kargo self clean`: remove the global caches and report what that freed.
pub fn cmd_clean() -> Result<()> {
    let mut total_freed: u64 = 0;

    let cache_dir = kargo_util::dirs_path().join("cache");
    if cache_dir.is_dir() {
        let size = dir_size(&cache_dir);
        fs::remove_dir_all(&cache_dir).map_err(kargo_util::errors::KargoError::Io)?;
        ui::status("Removed", &format!("dependency cache ({})", format_bytes(size)));
        total_freed += size;
    }

    let build_cache = kargo_util::dirs_path().join("build-cache");
    if build_cache.is_dir() {
        let size = dir_size(&build_cache);
        fs::remove_dir_all(&build_cache).map_err(kargo_util::errors::KargoError::Io)?;
        ui::status("Removed", &format!("build cache ({})", format_bytes(size)));
        total_freed += size;
    }

    if total_freed == 0 {
        ui::status_success("Finished", "nothing to clean");
    } else {
        ui::status_success("Finished", &format!("freed {}", format_bytes(total_freed)));
    }

    Ok(())
}

/// `kargo self update`: check for a newer release and, unless `check_only`, install it.
pub async fn cmd_update(pkg_version: &str, check_only: bool) -> Result<()> {
    ui::status_info("Current", &format!("Kargo {pkg_version}"));
    ui::status("Checking", "for updates");

    match ops_self_update::check_for_update(pkg_version).await? {
        UpdateCheck::UpToDate(v) => {
            ui::status_success("Finished", &format!("already up to date (v{v})"));
        }
        UpdateCheck::Available(info) => {
            ui::status_info("Available", &format!("{} -> {}", info.current, info.latest));

            if check_only {
                ui::note("run `kargo self update` to install");
                return Ok(());
            }

            ops_self_update::apply_update(&info).await?;
            ui::status_success("Updated", &format!("Kargo {}", info.latest));
            ui::note("restart your shell, or run `kargo --version` to verify");
        }
    }

    Ok(())
}

fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_switches_unit_at_each_power_of_1024() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024 - 1), "1024.0 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.0 GB");
        assert_eq!(
            format_bytes(1024 * 1024 * 1024 * 5 / 2),
            "2.5 GB",
            "one decimal place, so a 2.5 GB cache does not read as 2 GB"
        );
    }

    #[test]
    fn cmd_info_reports_on_whatever_is_installed() {
        // Read-only: it probes the user's `~/.kargo` and the system SDKs and
        // prints what it finds, so it has to succeed on a machine with nothing
        // installed as readily as on a fully set up one.
        cmd_info("0.0.0-test").expect("`kargo self info` is a report and cannot fail");
    }
}
