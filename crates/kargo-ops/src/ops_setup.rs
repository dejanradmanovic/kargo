//! Toolchain and SDK setup shared by `new`, `init`, and `build`.
//!
//! Two entry points:
//! - [`post_scaffold`] — interactive, best-effort (used by `new`/`init`)
//! - [`preflight`] — strict, returns errors if something is missing (used by `build`)

use std::path::Path;

use kargo_core::config::GlobalConfig;
use kargo_core::defaults::DEFAULT_ANDROID_COMPILE_SDK;
use kargo_core::manifest::Manifest;
use kargo_toolchain::discovery::ToolchainPaths;
use kargo_toolchain::install;
use kargo_toolchain::sdk;
use kargo_toolchain::version::KotlinVersion;
use kargo_util::errors::KargoError;
use kargo_util::ui;

// ---------------------------------------------------------------------------
// Pre-build preflight (strict)
// ---------------------------------------------------------------------------

/// Result of a successful preflight check.
pub struct PreflightResult {
    pub toolchain: ToolchainPaths,
    pub jdk: sdk::JdkInfo,
    pub java_target: String,
    pub android_sdk: Option<sdk::AndroidSdkInfo>,
    pub xcode: Option<sdk::XcodeInfo>,
}

/// Verify that all required toolchains and SDKs are available before building.
///
/// Unlike `post_scaffold`, this function returns hard errors when something
/// critical is missing. It will auto-download the Kotlin compiler if
/// `auto_download` is enabled in the global config, but will not interactively
/// prompt the user for JDK/SDK installation — those must already be present.
pub async fn preflight(project_dir: &Path) -> miette::Result<PreflightResult> {
    let manifest = load_manifest(project_dir)?;
    let config = match GlobalConfig::load() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("Failed to load global config, using defaults: {e}");
            GlobalConfig::default()
        }
    };
    let mirror = config.toolchain.kotlin_mirror.as_deref();

    // 1. Kotlin compiler
    let version: KotlinVersion =
        manifest
            .package
            .kotlin
            .parse()
            .map_err(|e| KargoError::Toolchain {
                message: format!("Invalid kotlin version '{}': {e}", manifest.package.kotlin),
            })?;

    let toolchain = kargo_toolchain::discovery::resolve_toolchain(
        &version,
        config.toolchain.auto_download,
        mirror,
    )
    .await?;

    // 2. JDK (always required for Kotlin compilation)
    let java_target = manifest
        .targets
        .values()
        .find_map(|tc| tc.java_target.as_deref())
        .unwrap_or("21");
    let required_major: u32 = java_target.parse().unwrap_or(21);

    let jdk = sdk::discover_jdk_for_target(config.toolchain.jdk.as_deref(), required_major)
        .ok_or_else(|| {
            // Check if there's *any* JDK to give a better error message
            let hint = match sdk::discover_jdk(config.toolchain.jdk.as_deref()) {
                Some(found) => format!(
                    "\n  Found JDK {} at {}, but java-target requires >= {java_target}.",
                    found.version,
                    found.home.display()
                ),
                None => String::new(),
            };
            KargoError::Toolchain {
                message: format!(
                    "No JDK >= {java_target} found. Kotlin requires a compatible JDK.{hint}\n  \
                 Set JAVA_HOME, configure [toolchain].jdk in ~/.kargo/config.toml,\n  \
                 or install one with: kargo toolchain install --jdk {java_target}"
                ),
            }
        })?;

    // 3. Target-specific checks
    let has_android = manifest.targets.keys().any(|k| k == "android");
    let has_apple = manifest
        .targets
        .keys()
        .any(|k| k.starts_with("ios") || k.starts_with("macos"));

    let android_sdk = if has_android {
        let compile_sdk = manifest
            .targets
            .get("android")
            .and_then(|tc| tc.compile_sdk)
            .unwrap_or(DEFAULT_ANDROID_COMPILE_SDK);

        let info = sdk::discover_android_sdk().ok_or_else(|| KargoError::Toolchain {
            message: format!(
                "Android SDK not found (required for android target, compile-sdk {compile_sdk}).\n  \
                 Set ANDROID_HOME or install with: kargo toolchain install --android"
            ),
        })?;

        // Validate that the required platform is installed; auto-install if possible
        if !sdk::has_platform(&info, compile_sdk) {
            sdk::ensure_android_components(&info, compile_sdk)?;
        }

        Some(info)
    } else {
        None
    };

    let xcode = if has_apple {
        let info = sdk::discover_xcode().ok_or_else(|| KargoError::Toolchain {
            message: "Xcode not found (required for iOS/macOS targets).\n  \
                      Install from the App Store or run: xcode-select --install"
                .to_string(),
        })?;
        Some(info)
    } else {
        None
    };

    Ok(PreflightResult {
        toolchain,
        jdk,
        java_target: java_target.to_string(),
        android_sdk,
        xcode,
    })
}

/// Print a summary of the preflight result.
pub fn print_preflight_summary(result: &PreflightResult) {
    ui::note(&format!(
        "Kotlin {} at {}",
        result.toolchain.version,
        result.toolchain.home.display()
    ));
    ui::note(&format!(
        "JDK {} at {} (java-target: {})",
        result.jdk.version,
        result.jdk.home.display(),
        result.java_target,
    ));
    if let Some(ref android) = result.android_sdk {
        let platforms: Vec<String> = android
            .installed_platforms
            .iter()
            .map(|p| p.to_string())
            .collect();
        ui::note(&format!(
            "Android SDK at {} (platforms: {})",
            android.home.display(),
            if platforms.is_empty() {
                "none".to_string()
            } else {
                platforms.join(", ")
            }
        ));
    }
    if let Some(ref xcode) = result.xcode {
        let ver = xcode.version.as_deref().unwrap_or("unknown");
        ui::note(&format!("Xcode {ver} at {}", xcode.sdk_path.display()));
    }
}

// ---------------------------------------------------------------------------
// Post-scaffold (interactive, best-effort)
// ---------------------------------------------------------------------------

/// Run toolchain and SDK setup after project scaffolding.
///
/// Called after `kargo new` and `kargo init`. All errors are non-fatal
/// (printed as warnings) — the project is always created regardless.
pub async fn post_scaffold(project_dir: &Path) {
    ui::blank();
    ui::status("Setting up", "toolchain and dependencies");

    let manifest_path = project_dir.join("Kargo.toml");
    if !manifest_path.is_file() {
        return;
    }

    let config = match GlobalConfig::load() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("Failed to load global config, using defaults: {e}");
            GlobalConfig::default()
        }
    };
    let mirror = config.toolchain.kotlin_mirror.as_deref();

    setup_kotlin(&manifest_path, &config, mirror).await;

    let manifest_content = match std::fs::read_to_string(&manifest_path) {
        Ok(c) => c,
        Err(_) => return,
    };
    let manifest = match Manifest::parse_toml(&manifest_content) {
        Ok(m) => m,
        Err(_) => return,
    };

    setup_jdk(&config, &manifest).await;
    setup_target_sdks(&manifest).await;

    resolve_lockfile(project_dir).await;

    ui::blank();
    ui::status_success("Ready", "run `kargo build` to compile");
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn load_manifest(project_dir: &Path) -> miette::Result<Manifest> {
    let manifest_path = kargo_util::fs::find_ancestor_with(project_dir, "Kargo.toml")
        .map(|d| d.join("Kargo.toml"))
        .ok_or_else(|| KargoError::Toolchain {
            message: "No Kargo.toml found in this directory or any parent".to_string(),
        })?;

    Manifest::from_path(&manifest_path)
}

async fn setup_kotlin(manifest_path: &Path, config: &GlobalConfig, mirror: Option<&str>) {
    let version = match KotlinVersion::from_manifest(manifest_path) {
        Ok(v) => v,
        Err(e) => {
            ui::status_warn("Warning", &format!("could not read Kotlin version: {e}"));
            return;
        }
    };

    if install::is_installed(&version) {
        ui::note(&format!("Kotlin {version} already installed"));
    } else if config.toolchain.auto_download {
        match install::install_kotlin(&version, mirror).await {
            Ok(_) => {}
            Err(e) => {
                ui::status_warn(
                    "Warning",
                    &format!("failed to install Kotlin {version}: {e}"),
                );
            }
        }
    } else {
        ui::status_warn("Warning", &format!("Kotlin {version} is not installed"));
        ui::note(&format!("run `kargo toolchain install {version}`"));
    }

    if install::get_default().is_none() {
        let _ = install::set_default(&version);
    }
}

async fn setup_jdk(config: &GlobalConfig, manifest: &Manifest) {
    let java_target = manifest
        .targets
        .values()
        .find_map(|tc| tc.java_target.as_deref())
        .unwrap_or("21");
    let required_major: u32 = java_target.parse().unwrap_or(21);

    match sdk::discover_jdk_for_target(config.toolchain.jdk.as_deref(), required_major) {
        Some(jdk) => {
            ui::note(&format!(
                "JDK {} at {} (satisfies >= {java_target})",
                jdk.version,
                jdk.home.display()
            ));
        }
        None => {
            // Check if there's a JDK but wrong version
            if let Some(found) = sdk::discover_jdk(config.toolchain.jdk.as_deref()) {
                ui::status_warn(
                    "Warning",
                    &format!(
                        "JDK {} found, but java-target requires >= {java_target}",
                        found.version
                    ),
                );
            }
            match sdk::prompt_and_install_jdk(java_target).await {
                Ok(jdk) => {
                    ui::note(&format!("JDK {} ready", jdk.version));
                }
                Err(e) => {
                    ui::status_warn("Warning", &format!("JDK not available: {e}"));
                    ui::note(&format!(
                        "set JAVA_HOME, or run `kargo toolchain install --jdk {java_target}`"
                    ));
                }
            }
        }
    }
}

async fn setup_target_sdks(manifest: &Manifest) {
    let has_android = manifest.targets.keys().any(|k| k == "android");
    let has_ios = manifest
        .targets
        .keys()
        .any(|k| k.starts_with("ios") || k.starts_with("macos"));

    if has_android {
        let compile_sdk = manifest
            .targets
            .get("android")
            .and_then(|tc| tc.compile_sdk)
            .unwrap_or(DEFAULT_ANDROID_COMPILE_SDK);

        match sdk::discover_android_sdk() {
            Some(android) => {
                ui::note(&format!("Android SDK at {}", android.home.display()));
                if sdk::has_platform(&android, compile_sdk) {
                    ui::note(&format!("android-{compile_sdk} platform installed"));
                } else {
                    ui::status("Installing", &format!("android-{compile_sdk} platform"));
                    if let Err(e) = sdk::ensure_android_components(&android, compile_sdk) {
                        ui::status_warn(
                            "Warning",
                            &format!("could not install android-{compile_sdk}: {e}"),
                        );
                    }
                }
            }
            None => match sdk::prompt_and_install_android_sdk(compile_sdk).await {
                Ok(android) => {
                    ui::note(&format!("Android SDK ready at {}", android.home.display()));
                }
                Err(_) => {
                    ui::status_warn("Warning", "Android SDK not configured");
                    ui::note("set ANDROID_HOME, or run `kargo toolchain install --android`");
                }
            },
        }
    }

    if has_ios {
        match sdk::discover_xcode() {
            Some(xcode) => {
                let ver = xcode.version.as_deref().unwrap_or("unknown");
                ui::note(&format!("Xcode {} at {}", ver, xcode.sdk_path.display()));
            }
            None => {
                ui::status_warn(
                    "Warning",
                    "Xcode not found (required for iOS/macOS targets)",
                );
                sdk::print_xcode_instructions();
            }
        }
    }
}

/// Resolve dependencies and generate `Kargo.lock` after scaffolding.
///
/// Best-effort: errors are printed as warnings but never block project creation.
async fn resolve_lockfile(project_dir: &Path) {
    let manifest_path = project_dir.join("Kargo.toml");
    let manifest = match Manifest::from_path(&manifest_path) {
        Ok(m) => m,
        Err(_) => return,
    };

    if manifest.dependencies.is_empty() && manifest.dev_dependencies.is_empty() {
        return;
    }

    ui::status("Resolving", "dependencies");

    if let Err(e) = crate::ops_fetch::fetch(project_dir, false).await {
        ui::status_warn("Warning", &format!("failed to resolve dependencies: {e}"));
    }
}

/// Ensure the lockfile is present and up-to-date before building.
///
/// Called during `preflight`. If the lockfile is missing or stale, triggers
/// a fresh resolution. Also verifies cached JAR checksums against the lockfile
/// to detect corruption or tampering.
pub async fn ensure_lockfile(project_dir: &Path) -> miette::Result<()> {
    let manifest_path = project_dir.join("Kargo.toml");
    let manifest = Manifest::from_path(&manifest_path)?;

    if manifest.dependencies.is_empty()
        && manifest.dev_dependencies.is_empty()
        && manifest.ksp.is_empty()
        && manifest.kapt.is_empty()
    {
        return Ok(());
    }

    let lockfile_path = project_dir.join("Kargo.lock");
    let needs_resolve = if lockfile_path.is_file() {
        match kargo_core::lockfile::Lockfile::from_path(&lockfile_path) {
            Ok(lf) => {
                let declared = crate::ops_fetch::collect_declared_deps(&manifest);
                if !lf.is_up_to_date(&declared) {
                    true
                } else {
                    let cache = kargo_maven::cache::LocalCache::new(project_dir);
                    lf.package.iter().any(|pkg| {
                        let scope = pkg.scope.as_deref().unwrap_or("compile");
                        if scope == "ksp" || scope == "kapt" {
                            return false;
                        }
                        cache
                            .get_jar(&pkg.group, &pkg.name, &pkg.version, None)
                            .is_none()
                    })
                }
            }
            Err(_) => true,
        }
    } else {
        true
    };

    if needs_resolve {
        crate::ops_fetch::fetch(project_dir, false).await?;
    }

    // Verify cached JAR checksums against the lockfile
    if let Ok(lf) = kargo_core::lockfile::Lockfile::from_path(&lockfile_path) {
        verify_cached_checksums(project_dir, &lf)?;
    }

    Ok(())
}

/// Verify that cached JARs match the checksums recorded in `Kargo.lock`.
///
/// Skips entries without a recorded checksum or without a cached JAR.
fn verify_cached_checksums(
    project_dir: &Path,
    lockfile: &kargo_core::lockfile::Lockfile,
) -> miette::Result<()> {
    let cache = kargo_maven::cache::LocalCache::new(project_dir);

    let mut tasks: Vec<(String, std::path::PathBuf, String)> = Vec::new();

    for pkg in &lockfile.package {
        let expected = match &pkg.checksum {
            Some(c) if !c.is_empty() => c.clone(),
            _ => continue,
        };

        let jar_path = match cache.get_jar(&pkg.group, &pkg.name, &pkg.version, None) {
            Some(p) => p,
            None => continue,
        };

        let key = format!("{}:{}:{}", pkg.group, pkg.name, pkg.version);
        tasks.push((key, jar_path, expected));
    }

    // Hash JARs in parallel using thread scope with streaming hashing
    let results: Vec<miette::Result<()>> = std::thread::scope(|s| {
        let handles: Vec<_> = tasks
            .iter()
            .map(|(key, jar_path, expected)| {
                let key = key.clone();
                let jar_path = jar_path.clone();
                let expected = expected.clone();
                s.spawn(move || -> miette::Result<()> {
                    let actual =
                        kargo_util::hash::sha256_file_streaming(&jar_path).map_err(|e| {
                            KargoError::Fs {
                                message: format!("Failed to read cached JAR {key}: {e}"),
                            }
                        })?;
                    if actual != expected {
                        return Err(KargoError::Checksum {
                            message: format!(
                                "Checksum mismatch for {key}\n  \
                                 expected: {expected}\n  \
                                 actual:   {actual}",
                            ),
                        }
                        .into());
                    }
                    Ok(())
                })
            })
            .collect();

        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    for result in results {
        result?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kargo_core::lockfile::{LockedPackage, Lockfile};
    use std::path::PathBuf;

    const MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n";
    const JAR_BYTES: &[u8] = b"jar!";
    /// A well-formed digest that is deliberately not the one of `JAR_BYTES`.
    const WRONG_SHA256: &str = "8c25c1bf85d4c0d9c0ea0b1a1c60fcca0b7cdbd9ea4f2b0bf1e7eb0ee2d4b40a";

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, bytes).expect("the temp file is writable");
    }

    /// Place a JAR where `LocalCache` looks for it and return its real digest.
    fn cache_jar(project: &Path, group: &str, name: &str, version: &str) -> String {
        let jar = project
            .join(".kargo")
            .join("dependencies")
            .join(group.replace('.', "/"))
            .join(name)
            .join(version)
            .join(format!("{name}-{version}.jar"));
        write(&jar, JAR_BYTES);
        kargo_util::hash::sha256_file_streaming(&jar).expect("the cached JAR is readable")
    }

    fn locked(name: &str, checksum: Option<&str>) -> LockedPackage {
        LockedPackage {
            name: name.into(),
            group: "com.example".into(),
            version: "1.0.0".into(),
            checksum: checksum.map(str::to_string),
            source: None,
            scope: None,
            targets: vec![],
            dependencies: vec![],
        }
    }

    // -- load_manifest -----------------------------------------------------

    #[test]
    fn load_manifest_reads_the_manifest_in_the_given_directory() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("Kargo.toml"), MANIFEST.as_bytes());

        let manifest = load_manifest(tmp.path()).expect("the manifest is valid");

        assert_eq!(manifest.package.name, "demo");
    }

    #[test]
    fn load_manifest_walks_up_to_the_project_root() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("Kargo.toml"), MANIFEST.as_bytes());
        let nested = tmp.path().join("src").join("main").join("kotlin");
        std::fs::create_dir_all(&nested).expect("the temp dir is writable");

        let manifest =
            load_manifest(&nested).expect("a build run from a subdirectory finds the project");

        assert_eq!(manifest.package.name, "demo");
    }

    #[test]
    fn load_manifest_outside_a_project_says_so() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let err = load_manifest(tmp.path()).expect_err("there is no project here");

        assert!(
            err.to_string().contains("Kargo.toml"),
            "the message has to name the file that is missing: {err}"
        );
    }

    #[test]
    fn load_manifest_propagates_a_parse_error() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("Kargo.toml"), b"[package\nname =");

        assert!(
            load_manifest(tmp.path()).is_err(),
            "a malformed manifest is an error, not a default project"
        );
    }

    // -- verify_cached_checksums -------------------------------------------

    #[test]
    fn verify_cached_checksums_accepts_a_jar_that_matches() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let digest = cache_jar(tmp.path(), "com.example", "lib", "1.0.0");
        let lockfile = Lockfile {
            package: vec![locked("lib", Some(&digest))],
        };

        verify_cached_checksums(tmp.path(), &lockfile)
            .expect("a JAR whose digest matches the lockfile verifies");
    }

    #[test]
    fn verify_cached_checksums_rejects_a_jar_that_does_not() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        cache_jar(tmp.path(), "com.example", "lib", "1.0.0");
        let lockfile = Lockfile {
            package: vec![locked("lib", Some(WRONG_SHA256))],
        };

        let err = verify_cached_checksums(tmp.path(), &lockfile)
            .expect_err("a cached JAR that disagrees with the lockfile must not build");
        let msg = err.to_string();

        assert!(
            msg.contains("com.example:lib:1.0.0") && msg.contains(WRONG_SHA256),
            "the message names the artifact and the expected digest: {msg}"
        );
    }

    #[test]
    fn verify_cached_checksums_skips_entries_with_nothing_to_compare() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        cache_jar(tmp.path(), "com.example", "no-checksum", "1.0.0");
        let lockfile = Lockfile {
            package: vec![
                locked("no-checksum", None),
                locked("blank-checksum", Some("")),
                locked("not-cached", Some(WRONG_SHA256)),
            ],
        };

        verify_cached_checksums(tmp.path(), &lockfile)
            .expect("an entry with no checksum or no cached JAR has nothing to disagree with");
    }

    // -- ensure_lockfile ---------------------------------------------------

    #[tokio::test]
    async fn ensure_lockfile_does_nothing_for_a_project_with_no_dependencies() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        write(&tmp.path().join("Kargo.toml"), MANIFEST.as_bytes());

        ensure_lockfile(tmp.path())
            .await
            .expect("there is nothing to resolve, so no network is touched");

        assert!(
            !tmp.path().join("Kargo.lock").exists(),
            "a project with no dependencies needs no lockfile"
        );
    }

    #[tokio::test]
    async fn ensure_lockfile_without_a_manifest_is_an_error() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            ensure_lockfile(tmp.path()).await.is_err(),
            "there is no manifest to read dependencies from"
        );
    }

    // -- post_scaffold -----------------------------------------------------

    #[tokio::test]
    async fn post_scaffold_returns_early_without_a_manifest() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        // Best-effort by design: scaffolding has already happened by the time
        // this runs, so a missing manifest is a no-op rather than a failure.
        post_scaffold(tmp.path()).await;
    }

    // -- print_preflight_summary -------------------------------------------

    fn preflight_result() -> PreflightResult {
        PreflightResult {
            toolchain: ToolchainPaths {
                home: PathBuf::from("/kotlin/2.3.0"),
                version: "2.3.0".parse().expect("a literal Kotlin version parses"),
                kotlinc: PathBuf::from("/kotlin/2.3.0/bin/kotlinc"),
                kotlin_native: None,
            },
            jdk: sdk::JdkInfo {
                home: PathBuf::from("/jdk/21"),
                version: "21".to_string(),
            },
            java_target: "21".to_string(),
            android_sdk: None,
            xcode: None,
        }
    }

    #[test]
    fn print_preflight_summary_handles_a_jvm_only_result() {
        // `ui::note` writes to stderr, so this asserts only that every branch
        // formats without panicking.
        print_preflight_summary(&preflight_result());
    }

    #[test]
    fn print_preflight_summary_handles_android_and_xcode() {
        print_preflight_summary(&PreflightResult {
            android_sdk: Some(sdk::AndroidSdkInfo {
                home: PathBuf::from("/android-sdk"),
                has_cmdline_tools: true,
                installed_platforms: vec![34, 35],
                installed_build_tools: vec!["35.0.0".to_string()],
            }),
            xcode: Some(sdk::XcodeInfo {
                sdk_path: PathBuf::from("/Applications/Xcode.app"),
                version: None,
            }),
            ..preflight_result()
        });
    }

    #[test]
    fn print_preflight_summary_handles_an_android_sdk_with_no_platforms() {
        print_preflight_summary(&PreflightResult {
            android_sdk: Some(sdk::AndroidSdkInfo {
                home: PathBuf::from("/android-sdk"),
                has_cmdline_tools: false,
                installed_platforms: vec![],
                installed_build_tools: vec![],
            }),
            ..preflight_result()
        });
    }
}
