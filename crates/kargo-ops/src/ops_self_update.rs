//! Self-update via GitHub Releases.
//!
//! Checks the latest release tag, compares with the running version, and
//! downloads + replaces the binary if a newer version is available.

use std::fs;
use std::path::{Path, PathBuf};

use semver::Version;
use serde::Deserialize;

use kargo_util::errors::KargoError;
use kargo_util::ui;

const GITHUB_REPO: &str = "dejanradmanovic/kargo";
const GITHUB_API_BASE: &str = "https://api.github.com";

/// The one checksum file a release publishes, covering every platform asset.
/// Written by the `Generate checksums` step in `.github/workflows/release.yml`;
/// the names in it are bare filenames, because `sha256sum` is run from inside
/// the directory holding the archives.
const CHECKSUMS_ASSET: &str = "sha256sums.txt";

// -----------------------------------------------------------------------
// GitHub API types
// -----------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

// -----------------------------------------------------------------------
// Public types
// -----------------------------------------------------------------------

/// Information about an available update.
#[derive(Debug)]
pub struct UpdateInfo {
    pub current: Version,
    pub latest: Version,
    pub asset_url: String,
    pub asset_name: String,
    /// Where to fetch `sha256sums.txt` for this release. `None` when the
    /// release does not publish one, which `apply_update` refuses to install
    /// over. Resolved here rather than built from `asset_url` so the URL is one
    /// GitHub actually served.
    pub checksums_url: Option<String>,
}

/// Result of a version check.
#[derive(Debug)]
pub enum UpdateCheck {
    /// A newer version is available.
    Available(UpdateInfo),
    /// Already on the latest (or newer) version.
    UpToDate(Version),
}

// -----------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------

/// Query GitHub Releases for the latest version and compare with `current`.
pub async fn check_for_update(current_version: &str) -> miette::Result<UpdateCheck> {
    let current: Version = current_version
        .trim_start_matches('v')
        .parse()
        .map_err(|e| KargoError::Version {
            message: format!("cannot parse the running version `{current_version}`: {e}"),
        })?;

    let release = fetch_latest_release().await?;
    let latest: Version = release
        .tag_name
        .trim_start_matches('v')
        .parse()
        .map_err(|e| KargoError::Version {
            message: format!("cannot parse release tag `{}`: {e}", release.tag_name),
        })?;

    if current >= latest {
        return Ok(UpdateCheck::UpToDate(current));
    }

    let expected = platform_asset_name().ok_or_else(|| KargoError::Toolchain {
        message: "Unsupported OS/architecture for self-update".to_string(),
    })?;

    let asset = release
        .assets
        .iter()
        .find(|a| a.name == expected)
        .ok_or_else(|| KargoError::Toolchain {
            message: format!(
                "Release {} has no asset for this platform (expected '{expected}').\n  \
                 Available assets: {}",
                release.tag_name,
                release
                    .assets
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })?;

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_ASSET)
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateCheck::Available(UpdateInfo {
        current,
        latest,
        asset_url: asset.browser_download_url.clone(),
        asset_name: asset.name.clone(),
        checksums_url,
    }))
}

/// Download and install the update, replacing the currently running binary.
pub async fn apply_update(info: &UpdateInfo) -> miette::Result<()> {
    let current_exe = std::env::current_exe().map_err(KargoError::Io)?;

    let tmp_dir = tempfile::tempdir().map_err(KargoError::Io)?;
    let archive_path = tmp_dir.path().join(&info.asset_name);

    ui::status("Downloading", &format!("Kargo {}", info.latest));
    kargo_toolchain::download::download_file(&info.asset_url, &archive_path).await?;

    ui::status("Verifying", &info.asset_name);
    verify_download(info, &archive_path).await?;

    let new_binary = extract_binary(&archive_path, tmp_dir.path())?;

    replace_binary(&new_binary, &current_exe)?;

    // The caller reports the new version; saying it twice reads like two updates.
    Ok(())
}

// -----------------------------------------------------------------------
// Internals
// -----------------------------------------------------------------------

/// Check the downloaded archive against the release's `sha256sums.txt`.
///
/// Every failure here is an error, never a warning. This runs between the
/// download and `replace_binary`, so it is the only thing standing between a
/// file fetched over the network and the executable that is running; a warning
/// nobody reads would leave the update unverified in practice.
async fn verify_download(info: &UpdateInfo, archive: &Path) -> miette::Result<()> {
    let Some(url) = info.checksums_url.as_deref() else {
        return Err(KargoError::SelfUpdateIntegrity {
            message: format!(
                "Release v{} publishes no {CHECKSUMS_ASSET}, so {} cannot be verified.",
                info.latest, info.asset_name
            ),
        }
        .into());
    };

    let sums = fetch_checksums(url).await?;
    let actual = kargo_util::hash::sha256_file(archive)?;

    verify_against_sums(&sums, &info.asset_name, &actual, &info.latest)
}

/// The decision `verify_download` makes, with the two network calls and the
/// file read lifted out. Split out so the rules that decide whether a binary
/// gets installed are reachable from a test without an HTTP server.
fn verify_against_sums(
    sums: &str,
    asset_name: &str,
    archive_hash: &str,
    version: &Version,
) -> miette::Result<()> {
    let expected = kargo_util::hash::checksum_in_sums(sums, asset_name).ok_or_else(|| {
        KargoError::SelfUpdateIntegrity {
            message: format!(
                "{CHECKSUMS_ASSET} for v{version} has no usable row for {asset_name}."
            ),
        }
    })?;

    if archive_hash != expected {
        return Err(KargoError::SelfUpdateIntegrity {
            message: format!(
                "{asset_name} does not match the checksum published for v{version}.\n  \
                 expected: {expected}\n  \
                 actual:   {archive_hash}"
            ),
        }
        .into());
    }

    Ok(())
}

async fn fetch_checksums(url: &str) -> miette::Result<String> {
    let client = reqwest::Client::builder()
        .user_agent("kargo-self-update")
        .build()
        .map_err(|e| KargoError::Network {
            message: format!("HTTP client error: {e}"),
        })?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| KargoError::SelfUpdateIntegrity {
            message: format!("Cannot fetch {CHECKSUMS_ASSET} from {url}: {e}"),
        })?;

    if !resp.status().is_success() {
        return Err(KargoError::SelfUpdateIntegrity {
            message: format!(
                "Cannot fetch {CHECKSUMS_ASSET}: {url} returned HTTP {}",
                resp.status()
            ),
        }
        .into());
    }

    resp.text().await.map_err(|e| {
        KargoError::SelfUpdateIntegrity {
            message: format!("Cannot read {CHECKSUMS_ASSET} from {url}: {e}"),
        }
        .into()
    })
}

async fn fetch_latest_release() -> miette::Result<GhRelease> {
    let url = format!("{}/repos/{}/releases/latest", GITHUB_API_BASE, GITHUB_REPO);

    let client = reqwest::Client::builder()
        .user_agent("kargo-self-update")
        .build()
        .map_err(|e| KargoError::Network {
            message: format!("HTTP client error: {e}"),
        })?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| KargoError::Network {
            message: format!("Failed to reach GitHub: {e}"),
        })?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(KargoError::Network {
            message: format!(
                "No releases found for {GITHUB_REPO}.\n  \
                 Create a release at https://github.com/{GITHUB_REPO}/releases"
            ),
        }
        .into());
    }

    if !resp.status().is_success() {
        return Err(KargoError::Network {
            message: format!("GitHub API returned HTTP {} for {url}", resp.status()),
        }
        .into());
    }

    resp.json::<GhRelease>().await.map_err(|e| {
        KargoError::Network {
            message: format!("Failed to parse GitHub release JSON: {e}"),
        }
        .into()
    })
}

/// Expected asset filename for the current platform.
///
/// Convention: `kargo-<arch>-<target_triple_suffix>.<ext>`
///
/// Examples:
///   - `kargo-aarch64-apple-darwin.tar.gz`
///   - `kargo-x86_64-unknown-linux-gnu.tar.gz`
///   - `kargo-x86_64-pc-windows-msvc.zip`
fn platform_asset_name() -> Option<String> {
    let os = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(target_os = "linux") {
        "unknown-linux-gnu"
    } else if cfg!(target_os = "windows") {
        "pc-windows-msvc"
    } else {
        return None;
    };

    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else {
        return None;
    };

    let ext = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };

    Some(format!("kargo-{arch}-{os}.{ext}"))
}

/// Extract the `kargo` binary from the downloaded archive.
fn extract_binary(archive: &Path, dest_dir: &Path) -> miette::Result<PathBuf> {
    let name = archive.file_name().unwrap_or_default().to_string_lossy();

    if name.ends_with(".zip") {
        extract_binary_from_zip(archive, dest_dir)
    } else {
        extract_binary_from_tarball(archive, dest_dir)
    }
}

fn extract_binary_from_tarball(archive: &Path, dest_dir: &Path) -> miette::Result<PathBuf> {
    let status = std::process::Command::new("tar")
        .args(["xzf", &archive.to_string_lossy(), "-C"])
        .arg(dest_dir)
        .status()
        .map_err(|e| KargoError::Toolchain {
            message: format!("Failed to run tar: {e}"),
        })?;

    if !status.success() {
        return Err(KargoError::Toolchain {
            message: format!("tar extraction failed for {}", archive.display()),
        }
        .into());
    }

    find_kargo_binary(dest_dir)
}

fn extract_binary_from_zip(archive: &Path, dest_dir: &Path) -> miette::Result<PathBuf> {
    let file = fs::File::open(archive).map_err(KargoError::Io)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| KargoError::Toolchain {
        message: format!("Failed to open zip: {e}"),
    })?;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| KargoError::Toolchain {
            message: format!("Zip entry error: {e}"),
        })?;
        // See the note in `kargo_toolchain::install::extract_zip`: reject
        // escaping paths rather than rewriting them.
        let Some(rel_path) = entry.enclosed_name() else {
            return Err(KargoError::Toolchain {
                message: format!(
                    "{} contains an entry whose path escapes the archive root",
                    archive.display()
                ),
            }
            .into());
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(KargoError::Io)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(KargoError::Io)?;
            }
            let mut out = fs::File::create(&out_path).map_err(KargoError::Io)?;
            std::io::copy(&mut entry, &mut out).map_err(|e| KargoError::Toolchain {
                message: format!("Extract error: {e}"),
            })?;
        }
    }

    find_kargo_binary(dest_dir)
}

/// Locate the `kargo` binary inside the extracted directory.
fn find_kargo_binary(dir: &Path) -> miette::Result<PathBuf> {
    let bin_name = if cfg!(target_os = "windows") {
        "kargo.exe"
    } else {
        "kargo"
    };

    let direct = dir.join(bin_name);
    if direct.is_file() {
        return Ok(direct);
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            let candidate = entry.path().join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(KargoError::Toolchain {
        message: format!(
            "Could not find '{bin_name}' in the downloaded archive.\n  \
             Contents of {}:\n  {}",
            dir.display(),
            ls_dir(dir),
        ),
    }
    .into())
}

fn ls_dir(dir: &Path) -> String {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_string()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Replace the running binary with the new one.
fn replace_binary(new_binary: &Path, current_exe: &Path) -> miette::Result<()> {
    let backup = current_exe.with_extension("old");

    if let Err(e) = fs::remove_file(&backup) {
        tracing::warn!("Failed to remove old backup file {}: {e}", backup.display());
    }

    fs::rename(current_exe, &backup).map_err(|e| KargoError::Toolchain {
        message: format!(
            "Cannot rename current binary to {}: {e}\n  \
             You may need to run with elevated permissions.",
            backup.display()
        ),
    })?;

    fs::copy(new_binary, current_exe).map_err(|e| {
        if let Err(revert_err) = fs::rename(&backup, current_exe) {
            tracing::warn!(
                "Failed to restore backup {}: {revert_err}",
                backup.display()
            );
        }
        KargoError::Toolchain {
            message: format!(
                "Failed to install new binary to {}: {e}",
                current_exe.display()
            ),
        }
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(current_exe, fs::Permissions::from_mode(0o755)) {
            tracing::warn!(
                "Failed to set permissions on {}: {e}",
                current_exe.display()
            );
        }
    }

    if let Err(e) = fs::remove_file(&backup) {
        tracing::warn!("Failed to remove backup file {}: {e}", backup.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const ASSET: &str = "kargo-x86_64-unknown-linux-gnu.tar.gz";

    fn version() -> Version {
        Version::parse("0.3.0").expect("literal version parses")
    }

    fn sums() -> String {
        format!(
            "{HASH}  {ASSET}\n{}  kargo-x86_64-pc-windows-msvc.zip\n",
            "b".repeat(64)
        )
    }

    #[test]
    fn verify_against_sums_accepts_a_matching_hash() {
        assert!(verify_against_sums(&sums(), ASSET, HASH, &version()).is_ok());
    }

    #[test]
    fn verify_against_sums_rejects_a_mismatch_naming_both_hashes() {
        let actual = "c".repeat(64);
        let err = verify_against_sums(&sums(), ASSET, &actual, &version())
            .expect_err("a hash that is not the published one must not verify");
        let msg = err.to_string();
        assert!(
            msg.contains(HASH) && msg.contains(&actual) && msg.contains(ASSET),
            "the message has to name the asset and both hashes, so a corrupt download \
             reads differently from the wrong row: {msg}"
        );
    }

    #[test]
    fn verify_against_sums_rejects_an_asset_with_no_row() {
        let err = verify_against_sums(
            &sums(),
            "kargo-aarch64-apple-darwin.tar.gz",
            HASH,
            &version(),
        )
        .expect_err("an asset absent from sha256sums.txt cannot be verified");
        assert!(err.to_string().contains(CHECKSUMS_ASSET), "got: {err}");
    }

    #[test]
    fn verify_against_sums_rejects_a_malformed_row_rather_than_comparing_it() {
        // `checksum_in_sums` discards a hash that is not 64 hex digits, so this
        // reads as a missing row. The point is that it is never a silent pass.
        let err = verify_against_sums(&format!("notahash  {ASSET}\n"), ASSET, HASH, &version())
            .expect_err("a malformed row must not verify anything");
        assert!(err.to_string().contains(CHECKSUMS_ASSET), "got: {err}");
    }

    #[tokio::test]
    async fn verify_download_refuses_a_release_with_no_checksums_asset() {
        let info = UpdateInfo {
            current: Version::parse("0.2.0").expect("literal version parses"),
            latest: version(),
            asset_url: "https://example.invalid/kargo.tar.gz".to_string(),
            asset_name: ASSET.to_string(),
            checksums_url: None,
        };
        // Refused before the archive is read, so the path need not exist: a
        // release with nothing to verify against fails on that alone.
        let err = verify_download(&info, Path::new("does-not-exist"))
            .await
            .expect_err("no checksums asset means the update is unverifiable");
        assert!(err.to_string().contains(CHECKSUMS_ASSET), "got: {err}");
    }
}
