//! Operation: manage the build cache, compiler metadata, and Kotlin daemon.

use kargo_compiler::build_cache::BuildCache;
use kargo_util::errors::KargoError;
use kargo_util::fs::dir_size;
use kargo_util::ui;

/// Print cache statistics.
pub fn stats() -> miette::Result<()> {
    let cache = BuildCache::new(BuildCache::default_path(), None);
    let size = cache.size();
    let entries = cache.entry_count();

    ui::data(&format!(
        "Build cache: {}",
        BuildCache::default_path().display()
    ));
    ui::data(&format!("  Entries: {entries}"));
    ui::data(&format!("  Size:    {}", format_size(size)));

    // Project-level metadata
    if let Ok(cwd) = std::env::current_dir() {
        let kargo_dir = cwd.join(".kargo");
        let fp_dir = kargo_dir.join("fingerprints");
        let deps_dir = kargo_dir.join("dependencies");

        if fp_dir.is_dir() || deps_dir.is_dir() {
            ui::data("");
            ui::data("Project metadata (.kargo/):");
        }
        if deps_dir.is_dir() {
            ui::data(&format!(
                "  Dependencies: {}",
                format_size(dir_size(&deps_dir))
            ));
        }
        if fp_dir.is_dir() {
            ui::data(&format!(
                "  Fingerprints: {}",
                format_size(dir_size(&fp_dir))
            ));
        }
    }

    Ok(())
}

/// Clear the global build cache, cached dependencies, and project-level metadata.
pub fn clean() -> miette::Result<()> {
    let cache = BuildCache::new(BuildCache::default_path(), None);
    let freed = cache.clean()?;
    ui::status(
        "Removed",
        &format!("build cache ({} freed)", format_size(freed)),
    );

    if let Ok(cwd) = std::env::current_dir() {
        let kargo_dir = cwd.join(".kargo");

        // Cached Maven dependencies (.kargo/dependencies/)
        let deps_path = kargo_dir.join("dependencies");
        if deps_path.is_dir() {
            let freed = dir_size(&deps_path);
            if let Err(e) = std::fs::remove_dir_all(&deps_path) {
                tracing::warn!(
                    "Failed to remove dependencies cache {}: {e}",
                    deps_path.display()
                );
            }
            if freed > 0 {
                ui::status(
                    "Removed",
                    &format!("cached dependencies ({} freed)", format_size(freed)),
                );
            }
        }

        // Build fingerprints (.kargo/fingerprints/)
        let fp_path = kargo_dir.join("fingerprints");
        if fp_path.is_dir() {
            let freed = dir_size(&fp_path);
            if let Err(e) = std::fs::remove_dir_all(&fp_path) {
                tracing::warn!(
                    "Failed to remove fingerprints directory {}: {e}",
                    fp_path.display()
                );
            }
            if freed > 0 {
                ui::status(
                    "Removed",
                    &format!("compiler metadata ({} freed)", format_size(freed)),
                );
            }
        }
    }

    Ok(())
}

/// Stop the Kotlin compiler daemon (if any).
pub async fn stop_daemon() -> miette::Result<()> {
    let cwd = std::env::current_dir().map_err(KargoError::Io)?;
    let preflight = crate::ops_setup::preflight(&cwd).await;

    let kotlinc = match preflight {
        Ok(ref pf) => pf.toolchain.kotlinc.clone(),
        Err(_) => {
            let toolchains_dir = kargo_util::dirs_path().join("toolchains");
            let mut found = None;
            if let Ok(entries) = std::fs::read_dir(&toolchains_dir) {
                for entry in entries.flatten() {
                    let bin = kargo_toolchain::discovery::launcher(&entry.path(), "kotlinc");
                    if bin.is_file() {
                        found = Some(bin);
                        break;
                    }
                }
            }
            found.ok_or_else(|| KargoError::Toolchain {
                message: "no Kotlin toolchain found, so no daemon could be running".into(),
            })?
        }
    };

    // The daemon client sits next to kotlinc and follows the same launcher
    // convention, so it needs the same `.bat` on Windows.
    let daemon_client = kotlinc.with_file_name(if cfg!(windows) {
        "kotlin-daemon-client.bat"
    } else {
        "kotlin-daemon-client"
    });
    if daemon_client.is_file() {
        let cmd =
            kargo_util::process::CommandBuilder::new(daemon_client.to_string_lossy().to_string())
                .arg("--shutdown");
        match cmd.exec() {
            Ok(output) if output.status.success() => {
                ui::status_success("Stopped", "Kotlin daemon");
                return Ok(());
            }
            _ => {}
        }
    }

    ui::status_info("Daemon", "not running (or already stopped)");
    Ok(())
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}
