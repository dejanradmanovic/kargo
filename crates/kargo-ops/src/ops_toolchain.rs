//! Toolchain management operations: install, list, remove, use, path.

use std::path::PathBuf;

use miette::Result;

use kargo_core::config::GlobalConfig;
use kargo_core::manifest::Manifest;
use kargo_toolchain::install;
use kargo_toolchain::sdk;
use kargo_toolchain::version::KotlinVersion;
use kargo_util::ui;

fn try_load_project_manifest() -> Option<Manifest> {
    let cwd = std::env::current_dir().ok()?;
    let manifest_dir = kargo_util::fs::find_ancestor_with(&cwd, "Kargo.toml")?;
    Manifest::from_path(&manifest_dir.join("Kargo.toml")).ok()
}

pub async fn cmd_install(
    version_str: Option<&str>,
    jdk_version: Option<&str>,
    android_version: Option<&str>,
) -> Result<()> {
    let manifest = try_load_project_manifest();
    let wants_jdk = jdk_version.is_some();
    let wants_android = android_version.is_some();

    let kotlin_version: Option<String> = match version_str {
        Some(v) => Some(v.to_string()),
        None => manifest.as_ref().map(|m| m.package.kotlin.clone()),
    };

    if kotlin_version.is_none() && !wants_jdk && !wants_android {
        return Err(kargo_util::errors::KargoError::Usage {
            message: "Nothing to install: name a Kotlin version, or pass an SDK flag".to_string(),
            help: "kargo toolchain install 2.3.0\n\
                   kargo toolchain install --jdk 17\n\
                   kargo toolchain install --android 34\n\
                   kargo toolchain install 2.3.0 --jdk --android\n\
                   Run inside a project to take the versions from Kargo.toml instead."
                .to_string(),
        }
        .into());
    }

    if let Some(ver_str) = &kotlin_version {
        let version: KotlinVersion =
            ver_str
                .parse()
                .map_err(|e| kargo_util::errors::KargoError::Toolchain {
                    message: format!("Invalid version '{ver_str}': {e}"),
                })?;

        let from = if version_str.is_some() {
            "argument"
        } else {
            "Kargo.toml"
        };

        let config = GlobalConfig::load()?;
        let mirror = config.toolchain.kotlin_mirror.as_deref();

        if install::is_installed(&version) {
            ui::note(&format!("Kotlin {version} already installed (from {from})"));
        } else {
            ui::status("Installing", &format!("Kotlin {version} (from {from})"));
            install::install_kotlin(&version, mirror).await?;
        }

        if install::get_default().is_none() {
            install::set_default(&version)?;
            ui::note("set as the default Kotlin version");
        }
    }

    if wants_jdk {
        let explicit_jdk = jdk_version.unwrap_or("21");
        let manifest_java_target = manifest
            .as_ref()
            .and_then(|m| m.targets.values().find_map(|tc| tc.java_target.clone()));

        let (java_ver, from) = if explicit_jdk != "21" {
            (explicit_jdk.to_string(), "argument")
        } else if let Some(ref target) = manifest_java_target {
            (target.clone(), "Kargo.toml")
        } else {
            ("21".to_string(), "default")
        };

        let required: u32 = java_ver.parse().unwrap_or(21);

        match sdk::discover_jdk_for_target(None, required) {
            Some(existing) => {
                ui::note(&format!(
                    "JDK {} already available at {} (satisfies >= {required}, from {from})",
                    existing.version,
                    existing.home.display()
                ));
            }
            None => {
                ui::note(&format!("JDK >= {required} required (from {from})"));
                sdk::prompt_and_install_jdk(&java_ver).await?;
            }
        }
    }

    if wants_android {
        let explicit_android = android_version.unwrap_or("35");

        let manifest_compile_sdk = manifest
            .as_ref()
            .and_then(|m| m.targets.get("android"))
            .and_then(|tc| tc.compile_sdk);

        let (compile_sdk, from) = if explicit_android != "35" {
            (explicit_android.parse::<u32>().unwrap_or(35), "argument")
        } else if let Some(sdk_level) = manifest_compile_sdk {
            (sdk_level, "Kargo.toml")
        } else {
            (35, "default")
        };

        match sdk::discover_android_sdk() {
            Some(info) => {
                ui::note(&format!("Android SDK at {}", info.home.display()));
                if sdk::has_platform(&info, compile_sdk) {
                    ui::note(&format!(
                        "android-{compile_sdk} already installed (from {from})"
                    ));
                } else {
                    ui::status(
                        "Installing",
                        &format!("android-{compile_sdk} (from {from})"),
                    );
                    sdk::ensure_android_components(&info, compile_sdk)?;
                }
            }
            None => {
                ui::status(
                    "Installing",
                    &format!("Android SDK with compile-sdk {compile_sdk} (from {from})"),
                );
                sdk::prompt_and_install_android_sdk(compile_sdk).await?;
            }
        }
    }

    Ok(())
}

pub fn cmd_list() -> Result<()> {
    let versions = install::list_installed();
    let default = install::get_default();

    // The listing itself is stdout: it is the output a caller would pipe. The
    // empty-case advice is stderr, so it never lands in a parsed listing.
    if versions.is_empty() {
        ui::status_info("Toolchains", "none installed");
        ui::note("install one with `kargo toolchain install <version>`");
        return Ok(());
    }

    ui::data("Installed Kotlin toolchains:");
    for v in &versions {
        let marker = if Some(v) == default.as_ref() {
            " (default)"
        } else {
            ""
        };
        let path = install::toolchain_dir(v);
        ui::data(&format!("  {v}{marker}  {}", path.display()));
    }

    let jdks = sdk::list_installed_jdks();
    if !jdks.is_empty() {
        ui::data("");
        ui::data("Managed JDKs:");
        for jdk in &jdks {
            ui::data(&format!("  JDK {} at {}", jdk.version, jdk.home.display()));
        }
    }

    if let Some(android) = sdk::discover_android_sdk() {
        ui::data("");
        ui::data(&format!("Android SDK at {}:", android.home.display()));
        if !android.installed_platforms.is_empty() {
            let platforms: Vec<String> = android
                .installed_platforms
                .iter()
                .map(|p| format!("android-{p}"))
                .collect();
            ui::data(&format!("  Platforms: {}", platforms.join(", ")));
        }
        if !android.installed_build_tools.is_empty() {
            ui::data(&format!(
                "  Build tools: {}",
                android.installed_build_tools.join(", ")
            ));
        }
    }

    Ok(())
}

pub fn cmd_remove(
    version_str: Option<&str>,
    jdk_version: Option<&str>,
    android: bool,
) -> Result<()> {
    if version_str.is_none() && jdk_version.is_none() && !android {
        return Err(kargo_util::errors::KargoError::Usage {
            message: "Nothing to remove: name a Kotlin version, or pass an SDK flag".to_string(),
            help: "kargo toolchain remove 2.3.0     removes that Kotlin toolchain\n\
                   kargo toolchain remove --jdk 21  removes that managed JDK\n\
                   kargo toolchain remove --android removes the managed Android SDK"
                .to_string(),
        }
        .into());
    }

    if let Some(ver) = version_str {
        let version: KotlinVersion =
            ver.parse()
                .map_err(|e| kargo_util::errors::KargoError::Toolchain {
                    message: format!("Invalid version '{ver}': {e}"),
                })?;

        let is_default = install::get_default().as_ref() == Some(&version);
        install::uninstall_kotlin(&version)?;
        ui::status("Removed", &format!("Kotlin {version}"));

        if is_default {
            ui::note("this was the default; set a new one with `kargo toolchain use <version>`");
        }
    }

    if let Some(jdk_ver) = jdk_version {
        sdk::remove_jdk(jdk_ver)?;
    }

    if android {
        let dir = sdk::managed_android_sdk_dir();
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(kargo_util::errors::KargoError::Io)?;
            ui::status(
                "Removed",
                &format!("managed Android SDK at {}", dir.display()),
            );
        } else {
            ui::status_warn(
                "Warning",
                &format!(
                    "no managed Android SDK at {}; only Kargo-managed SDKs can be removed",
                    dir.display()
                ),
            );
        }
    }

    Ok(())
}

pub async fn cmd_use(version_str: &str) -> Result<()> {
    let version: KotlinVersion =
        version_str
            .parse()
            .map_err(|e| kargo_util::errors::KargoError::Toolchain {
                message: format!("Invalid version '{version_str}': {e}"),
            })?;

    if !install::is_installed(&version) {
        ui::status("Installing", &format!("Kotlin {version}"));
        let config = GlobalConfig::load()?;
        let mirror = config.toolchain.kotlin_mirror.as_deref();
        install::install_kotlin(&version, mirror).await?;
    }

    install::set_default(&version)?;
    ui::status_success("Set", &format!("default to Kotlin {version}"));
    Ok(())
}

pub async fn cmd_path() -> Result<PathBuf> {
    let config = GlobalConfig::load()?;
    let mirror = config.toolchain.kotlin_mirror.as_deref();

    let cwd = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    let paths = match kargo_toolchain::discovery::resolve_project_toolchain(
        &cwd,
        config.toolchain.auto_download,
        mirror,
    )
    .await
    {
        Ok(p) => p,
        Err(_) => {
            let default = install::get_default().ok_or_else(|| {
                kargo_util::errors::KargoError::Toolchain {
                    message: "No Kargo project found and no default toolchain set".to_string(),
                }
            })?;
            kargo_toolchain::discovery::resolve_toolchain(
                &default,
                config.toolchain.auto_download,
                mirror,
            )
            .await?
        }
    };

    Ok(paths.home)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every test here is read-only: nothing is installed or removed, so they
    /// run against whatever the machine happens to have.
    #[test]
    fn cmd_list_reports_whatever_is_installed() {
        cmd_list().expect("listing toolchains is a report and cannot fail");
    }

    #[tokio::test]
    async fn cmd_install_with_no_version_and_no_sdk_flag_is_a_usage_error() {
        if try_load_project_manifest().is_some() {
            // A Kargo.toml above the crate would supply the version, which is
            // the other half of this branch and not what is under test here.
            return;
        }

        let err = cmd_install(None, None, None)
            .await
            .expect_err("there is nothing to install and nowhere to infer it from");
        let msg = format!("{err:?}");

        assert!(
            msg.contains("kargo toolchain install"),
            "the help has to show the forms that do work: {msg}"
        );
    }

    #[tokio::test]
    async fn cmd_install_rejects_an_unparseable_version_before_downloading() {
        let err = cmd_install(Some("not-a-version"), None, None)
            .await
            .expect_err("a version that cannot be parsed cannot be fetched");

        assert!(
            err.to_string().contains("not-a-version"),
            "the message quotes what was passed: {err}"
        );
    }

    #[test]
    fn cmd_remove_with_no_arguments_is_a_usage_error() {
        let err = cmd_remove(None, None, false)
            .expect_err("`kargo toolchain remove` on its own cannot guess a target");
        let msg = format!("{err:?}");

        assert!(
            msg.contains("kargo toolchain remove"),
            "the help has to show the forms that do work: {msg}"
        );
    }

    #[test]
    fn cmd_remove_rejects_an_unparseable_version_before_deleting_anything() {
        let err = cmd_remove(Some("2.x"), None, false)
            .expect_err("a version that cannot be parsed names no installed toolchain");

        assert!(err.to_string().contains("2.x"), "got: {err}");
    }
}
