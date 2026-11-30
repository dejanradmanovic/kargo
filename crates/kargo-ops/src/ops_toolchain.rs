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

/// A version to install, and where the request for it came from.
///
/// The source is reported in the status line, so a user can tell a flag from
/// a manifest value from a built-in default.
struct Requested<T> {
    version: T,
    from: &'static str,
}

/// `kargo toolchain install`: install what was asked for, or what the
/// project needs.
///
/// Installing nothing is a usage error rather than a silent success, since
/// the command with no argument outside a project cannot know what to fetch.
pub async fn cmd_install(
    version_str: Option<&str>,
    jdk_version: Option<&str>,
    android_version: Option<&str>,
) -> Result<()> {
    let manifest = try_load_project_manifest();
    let kotlin = kotlin_request(version_str, manifest.as_ref());

    if kotlin.is_none() && jdk_version.is_none() && android_version.is_none() {
        return Err(nothing_to_install());
    }

    if let Some(requested) = kotlin {
        install_kotlin(&requested).await?;
    }
    if let Some(requested) = jdk_version {
        let requested = jdk_request(requested, manifest.as_ref());
        let required = requested.version.parse().unwrap_or(21);
        install_jdk(sdk::discover_jdk_for_target(None, required), &requested).await?;
    }
    if let Some(requested) = android_version {
        let requested = android_request(requested, manifest.as_ref());
        install_android(sdk::discover_android_sdk(), &requested).await?;
    }

    Ok(())
}

fn nothing_to_install() -> miette::Report {
    kargo_util::errors::KargoError::Usage {
        message: "Nothing to install: name a Kotlin version, or pass an SDK flag".to_string(),
        help: "kargo toolchain install 2.3.0\n\
               kargo toolchain install --jdk 17\n\
               kargo toolchain install --android 34\n\
               kargo toolchain install 2.3.0 --jdk --android\n\
               Run inside a project to take the versions from Kargo.toml instead."
            .to_string(),
    }
    .into()
}

/// The Kotlin version to install: the argument, else the project's.
///
/// `None` means there is nothing to install and no project to ask.
fn kotlin_request(argument: Option<&str>, manifest: Option<&Manifest>) -> Option<Requested<String>> {
    match argument {
        Some(version) => Some(Requested {
            version: version.to_string(),
            from: "argument",
        }),
        None => manifest.map(|m| Requested {
            version: m.package.kotlin.clone(),
            from: "Kargo.toml",
        }),
    }
}

/// The JDK release to install: the argument, else the project's
/// `java-target`, else 21.
///
/// 21 is both the default and a legitimate argument, so an explicit
/// `--jdk 21` is reported as the default and loses to a `java-target`.
/// Telling them apart would need the flag's presence passed separately.
fn jdk_request(argument: &str, manifest: Option<&Manifest>) -> Requested<String> {
    if argument != "21" {
        return Requested {
            version: argument.to_string(),
            from: "argument",
        };
    }

    let declared = manifest.and_then(|m| m.targets.values().find_map(|target| target.java_target.clone()));
    match declared {
        Some(version) => Requested {
            version,
            from: "Kargo.toml",
        },
        None => Requested {
            version: "21".to_string(),
            from: "default",
        },
    }
}

/// The Android compile SDK to install, with the same caveat as `jdk_request`
/// about an explicit 35.
///
/// An argument that is not a number falls back to 35 rather than failing: the
/// install is still useful, and the status line says what it settled on.
fn android_request(argument: &str, manifest: Option<&Manifest>) -> Requested<u32> {
    if argument != "35" {
        return Requested {
            version: argument.parse().unwrap_or(35),
            from: "argument",
        };
    }

    let declared = manifest
        .and_then(|m| m.targets.get("android"))
        .and_then(|target| target.compile_sdk);
    match declared {
        Some(level) => Requested {
            version: level,
            from: "Kargo.toml",
        },
        None => Requested {
            version: 35,
            from: "default",
        },
    }
}

async fn install_kotlin(requested: &Requested<String>) -> Result<()> {
    let from = requested.from;
    let version: KotlinVersion = requested
        .version
        .parse()
        .map_err(|e| kargo_util::errors::KargoError::Toolchain {
            message: format!("Invalid version '{}': {e}", requested.version),
        })?;

    if install::is_installed(&version) {
        ui::note(&format!("Kotlin {version} already installed (from {from})"));
    } else {
        let config = GlobalConfig::load()?;
        ui::status("Installing", &format!("Kotlin {version} (from {from})"));
        install::install_kotlin(&version, config.toolchain.kotlin_mirror.as_deref()).await?;
    }

    // The first toolchain installed becomes the default, so a fresh machine
    // has one without a second command.
    if install::get_default().is_none() {
        install::set_default(&version)?;
        ui::note("set as the default Kotlin version");
    }
    Ok(())
}

/// Install a JDK only when nothing already on the machine satisfies it.
///
/// What is already there is passed in rather than discovered here, so the
/// decision can be exercised without one.
async fn install_jdk(discovered: Option<sdk::JdkInfo>, requested: &Requested<String>) -> Result<()> {
    let from = requested.from;
    let required: u32 = requested.version.parse().unwrap_or(21);

    match discovered {
        Some(existing) => ui::note(&format!(
            "JDK {} already available at {} (satisfies >= {required}, from {from})",
            existing.version,
            existing.home.display()
        )),
        None => {
            ui::note(&format!("JDK >= {required} required (from {from})"));
            sdk::prompt_and_install_jdk(&requested.version).await?;
        }
    }
    Ok(())
}

/// Install the Android platform, into an existing SDK where there is one.
///
/// The SDK is passed in rather than discovered here, for the same reason as
/// in `install_jdk`.
async fn install_android(discovered: Option<sdk::AndroidSdkInfo>, requested: &Requested<u32>) -> Result<()> {
    let (compile_sdk, from) = (requested.version, requested.from);

    let Some(info) = discovered else {
        ui::status(
            "Installing",
            &format!("Android SDK with compile-sdk {compile_sdk} (from {from})"),
        );
        sdk::prompt_and_install_android_sdk(compile_sdk).await?;
        return Ok(());
    };

    ui::note(&format!("Android SDK at {}", info.home.display()));
    if sdk::has_platform(&info, compile_sdk) {
        ui::note(&format!("android-{compile_sdk} already installed (from {from})"));
    } else {
        ui::status("Installing", &format!("android-{compile_sdk} (from {from})"));
        sdk::ensure_android_components(&info, compile_sdk)?;
    }
    Ok(())
}

/// `kargo toolchain list`: what is installed, with the default marked.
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
        let marker = if Some(v) == default.as_ref() { " (default)" } else { "" };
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
            ui::data(&format!("  Build tools: {}", android.installed_build_tools.join(", ")));
        }
    }

    Ok(())
}

/// `kargo toolchain remove`: delete an installed toolchain or SDK.
pub fn cmd_remove(version_str: Option<&str>, jdk_version: Option<&str>, android: bool) -> Result<()> {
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
        let version: KotlinVersion = ver.parse().map_err(|e| kargo_util::errors::KargoError::Toolchain {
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
            ui::status("Removed", &format!("managed Android SDK at {}", dir.display()));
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

/// `kargo toolchain use`: make one installed Kotlin version the default.
pub async fn cmd_use(version_str: &str) -> Result<()> {
    let version: KotlinVersion = version_str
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

/// `kargo toolchain path`: where the toolchain this project would use is.
///
/// Returns the path rather than printing it, so the caller decides whether it
/// goes to stdout for a script to read.
pub async fn cmd_path() -> Result<PathBuf> {
    let config = GlobalConfig::load()?;
    let mirror = config.toolchain.kotlin_mirror.as_deref();

    let cwd = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    let paths =
        match kargo_toolchain::discovery::resolve_project_toolchain(&cwd, config.toolchain.auto_download, mirror).await
        {
            Ok(p) => p,
            Err(_) => {
                let default = install::get_default().ok_or_else(|| kargo_util::errors::KargoError::Toolchain {
                    message: "No Kargo project found and no default toolchain set".to_string(),
                })?;
                kargo_toolchain::discovery::resolve_toolchain(&default, config.toolchain.auto_download, mirror).await?
            }
        };

    Ok(paths.home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the fixture manifest is valid TOML")
    }

    #[tokio::test]
    async fn a_jdk_that_is_already_there_is_not_installed_again() {
        let requested = Requested {
            version: "21".to_string(),
            from: "default",
        };
        let existing = sdk::JdkInfo {
            home: std::path::PathBuf::from("/opt/jdk-21"),
            version: "21".to_string(),
        };

        install_jdk(Some(existing), &requested)
            .await
            .expect("a JDK that satisfies the target needs no install");
    }

    #[tokio::test]
    async fn a_platform_that_is_already_installed_is_left_alone() {
        let requested = Requested {
            version: 34,
            from: "argument",
        };
        let installed = sdk::AndroidSdkInfo {
            home: std::path::PathBuf::from("/opt/android"),
            has_cmdline_tools: true,
            installed_platforms: vec![34],
            installed_build_tools: vec!["34.0.0".to_string()],
        };

        install_android(Some(installed), &requested)
            .await
            .expect("the platform is there, so there is nothing to install");
    }

    #[tokio::test]
    async fn a_missing_android_sdk_cannot_be_installed_without_someone_to_ask() {
        let requested = Requested {
            version: 35,
            from: "default",
        };

        let err = install_android(None, &requested)
            .await
            .expect_err("the install prompt has nobody to prompt under a test runner");

        assert!(
            format!("{err:?}").contains("Android SDK"),
            "the failure has to say what could not be installed: {err:?}"
        );
    }

    #[test]
    fn installing_with_no_argument_and_no_project_says_what_to_pass() {
        let err = nothing_to_install();
        let rendered = format!("{err:?}");

        assert!(
            rendered.contains("Nothing to install"),
            "the message has to say nothing happened: {rendered}"
        );
        for form in ["install 2.3.0", "--jdk 17", "--android 34", "Kargo.toml"] {
            assert!(
                rendered.contains(form),
                "the help has to show `{form}`, since the command does nothing without one: {rendered}"
            );
        }
    }

    #[test]
    fn a_named_kotlin_version_comes_from_the_argument() {
        let requested = kotlin_request(Some("2.2.0"), Some(&manifest(""))).expect("an argument is a request");

        assert_eq!(requested.version, "2.2.0", "the argument wins over the manifest");
        assert_eq!(
            requested.from, "argument",
            "the status line says where the version came from"
        );
    }

    #[test]
    fn an_unnamed_kotlin_version_comes_from_the_project() {
        let requested = kotlin_request(None, Some(&manifest(""))).expect("a project names a Kotlin version");

        assert_eq!(requested.version, "2.3.0");
        assert_eq!(requested.from, "Kargo.toml");
    }

    #[test]
    fn there_is_no_kotlin_request_outside_a_project() {
        assert!(
            kotlin_request(None, None).is_none(),
            "with no argument and no manifest there is no version to install"
        );
    }

    #[test]
    fn a_jdk_release_other_than_the_default_comes_from_the_argument() {
        let requested = jdk_request("17", Some(&manifest("[targets.jvm]\njava-target = \"11\"\n")));

        assert_eq!(requested.version, "17", "an explicit release wins over the manifest");
        assert_eq!(requested.from, "argument");
    }

    #[test]
    fn the_default_jdk_release_defers_to_the_projects_java_target() {
        let requested = jdk_request("21", Some(&manifest("[targets.jvm]\njava-target = \"17\"\n")));

        assert_eq!(
            requested.version, "17",
            "a project compiling for 17 needs a JDK that can, not the newest"
        );
        assert_eq!(requested.from, "Kargo.toml");
    }

    #[test]
    fn a_project_with_no_java_target_takes_the_built_in_jdk_release() {
        let requested = jdk_request("21", Some(&manifest("")));

        assert_eq!(requested.version, "21");
        assert_eq!(
            requested.from, "default",
            "nothing asked for a release, so it is the default"
        );
    }

    #[test]
    fn a_compile_sdk_other_than_the_default_comes_from_the_argument() {
        let requested = android_request("34", Some(&manifest("[targets.android]\ncompile-sdk = 33\n")));

        assert_eq!(requested.version, 34, "an explicit level wins over the manifest");
        assert_eq!(requested.from, "argument");
    }

    #[test]
    fn the_default_compile_sdk_defers_to_the_projects_declaration() {
        let requested = android_request("35", Some(&manifest("[targets.android]\ncompile-sdk = 33\n")));

        assert_eq!(
            requested.version, 33,
            "the project compiles against 33, so that is what it needs"
        );
        assert_eq!(requested.from, "Kargo.toml");
    }

    #[test]
    fn a_project_with_no_android_target_takes_the_built_in_compile_sdk() {
        let requested = android_request("35", Some(&manifest("[targets.jvm]\n")));

        assert_eq!(requested.version, 35);
        assert_eq!(requested.from, "default");
    }

    #[test]
    fn a_compile_sdk_that_is_not_a_number_falls_back_rather_than_failing() {
        let requested = android_request("thirty-four", None);

        assert_eq!(
            requested.version, 35,
            "an unparseable level still installs something usable, and the status line names it"
        );
        assert_eq!(requested.from, "argument");
    }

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
        let err = cmd_remove(None, None, false).expect_err("`kargo toolchain remove` on its own cannot guess a target");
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
