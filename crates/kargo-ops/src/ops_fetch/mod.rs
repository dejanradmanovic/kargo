//! Operation: resolve and download all dependencies.
//!
//! `fetch` is the orchestration. [`cached`] decides what is already on disk
//! and still trustworthy, [`fetching`] downloads the rest, [`prune`] decides
//! what the cache is allowed to forget, and [`verify`] is the standalone
//! `--verify` pass.

mod cached;
mod fetching;
mod prune;
mod verify;

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use kargo_core::lockfile::{Lockfile, ResolvedPackageInfo};
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_maven::download;
use kargo_resolver::resolver::{self, ResolutionResult};
use kargo_util::ui;

pub use verify::verify_checksums;

/// Fetch all dependencies: resolve, download artifacts to the project cache,
/// and update the lockfile.
pub async fn fetch(project_root: &Path, verbose: bool) -> miette::Result<()> {
    let started = Instant::now();
    let manifest = Manifest::from_path(&project_root.join("Kargo.toml"))?;
    let repos = resolver::build_repos(&manifest);
    let cache = LocalCache::shared(project_root);
    let lock_path = project_root.join("Kargo.lock");
    let existing_lock = crate::load_lockfile(project_root);

    let spinner = ui::spinner("Resolving dependencies...");
    let client = download::build_client()?;
    let result = resolver::resolve(&resolver::Request {
        manifest: &manifest,
        repos: &repos,
        cache: &cache,
        lockfile: existing_lock.as_ref(),
        client: &client,
    })
    .await?;
    spinner.finish_and_clear();

    if !result.conflicts.is_empty() && verbose {
        ui::diagnostic(result.conflicts.to_string().trim_end());
    }

    let survey = cached::survey(&result, &cache);
    let mut to_download = survey.missing.clone();
    let verified = survey.verify(&cached::locked_checksums(existing_lock.as_ref()));
    to_download.extend(verified.corrupted);

    let spinner = ui::spinner(&format!("Downloading {} dependencies...", result.artifacts.len()));
    let downloaded = fetching::download_all(
        &fetching::Request {
            artifacts: to_download,
            repos: &repos,
            cache: &cache,
            client: &client,
        },
        verbose,
    )
    .await?;
    spinner.finish_and_clear();

    let mut checksums = verified.checksums;
    let download_count = downloaded.len() as u32;

    // Where each jar came from: what this run was served, and for anything it
    // did not have to fetch, what the lockfile already recorded. Neither is a
    // guess, which is what the field used to be (kargo#185).
    let mut sources = previous_sources(existing_lock.as_ref());
    for (key, fetched) in downloaded {
        sources.insert(key.clone(), fetched.source);
        checksums.insert(key, fetched.checksum);
    }

    let pruned = prune::stale_artifacts(&cache, &manifest, &result);
    let lockfile = Lockfile::generate(resolution_to_lockfile_packages(&result, &checksums, &sources));
    lockfile.write_to(&lock_path)?;

    report(
        &Summary {
            total: result.artifacts.len(),
            downloaded: download_count,
            up_to_date: verified.up_to_date,
            pruned,
            elapsed: started.elapsed(),
        },
        verbose,
    );
    Ok(())
}

/// What a fetch did, as the closing line reports it.
struct Summary {
    total: usize,
    downloaded: u32,
    up_to_date: u32,
    pruned: u32,
    /// How long the whole fetch took, which is the part a cold cache makes
    /// worth knowing (kargo#226).
    elapsed: Duration,
}

impl Summary {
    /// The closing line's message, counts first and duration last, the way
    /// `build`, `check` and `test` close theirs.
    fn line(&self, verbose: bool) -> Option<String> {
        let Summary {
            total,
            downloaded,
            up_to_date,
            pruned,
            elapsed,
        } = *self;
        let took = ui::elapsed(elapsed);

        if downloaded > 0 || pruned > 0 || verbose {
            return Some(format!(
                "{total} dependencies, {downloaded} downloaded, {up_to_date} up-to-date, {pruned} pruned in {took}"
            ));
        }
        if total > 0 {
            return Some(format!("all {total} dependencies up-to-date in {took}"));
        }
        None
    }
}

fn report(summary: &Summary, verbose: bool) {
    if let Some(line) = summary.line(verbose) {
        ui::status("Fetched", &line);
    }
}

/// Collect `(group, artifact, version)` from all direct dependency sections.
pub fn collect_declared_deps(manifest: &Manifest) -> Vec<(String, String, String)> {
    use kargo_core::dependency::{Dependency, MavenCoordinate};

    let mut declared = Vec::new();

    let extract = |dep: &Dependency| -> Option<(String, String, String)> {
        match dep {
            Dependency::Short(s) => {
                let coord = MavenCoordinate::parse(s)?;
                Some((coord.group_id, coord.artifact_id, coord.version))
            }
            Dependency::Detailed(d) => Some((d.group.clone(), d.artifact.clone(), d.version.clone())),
            Dependency::Catalog(_) => None,
        }
    };

    for dep in manifest.dependencies.values() {
        if let Some(t) = extract(dep) {
            declared.push(t);
        }
    }
    for dep in manifest.dev_dependencies.values() {
        if let Some(t) = extract(dep) {
            declared.push(t);
        }
    }
    for target_deps in manifest.target.values() {
        for dep in target_deps.dependencies.values() {
            if let Some(t) = extract(dep) {
                declared.push(t);
            }
        }
    }

    for dep in manifest.ksp.values() {
        if let Some(t) = extract(dep) {
            declared.push(t);
        }
    }
    for dep in manifest.kapt.values() {
        if let Some(t) = extract(dep) {
            declared.push(t);
        }
    }

    declared
}

/// Convert resolution results into lockfile package descriptors.
pub fn resolution_to_lockfile_packages(
    result: &ResolutionResult,
    checksums: &HashMap<String, String>,
    sources: &HashMap<String, String>,
) -> Vec<ResolvedPackageInfo> {
    result
        .artifacts
        .iter()
        .map(|a| {
            let coord_key = format!("{}:{}:{}", a.group, a.artifact, a.version);
            ResolvedPackageInfo {
                group: a.group.clone(),
                artifact: a.artifact.clone(),
                version: a.version.clone(),
                scope: Some(a.scope.clone()),
                source: sources.get(&coord_key).cloned(),
                checksum: checksums.get(&coord_key).cloned(),
                targets: vec![],
                dependencies: a
                    .dependencies
                    .iter()
                    .map(|d| (d.group.clone(), d.artifact.clone(), d.version.clone()))
                    .collect(),
            }
        })
        .collect()
}

/// What the previous lockfile recorded about where each jar came from.
///
/// Carried forward for every artifact this run found already cached: nothing
/// was fetched, so nothing new was learned, and dropping the field would lose
/// provenance on every build after the first.
pub(crate) fn previous_sources(existing: Option<&Lockfile>) -> HashMap<String, String> {
    existing
        .map(|lock| {
            lock.package
                .iter()
                .filter_map(|pkg| {
                    let source = pkg.source.clone()?;
                    Some((format!("{}:{}:{}", pkg.group, pkg.name, pkg.version), source))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(downloaded: u32, pruned: u32, total: usize) -> Summary {
        Summary {
            total,
            downloaded,
            up_to_date: total as u32 - downloaded,
            pruned,
            elapsed: Duration::from_millis(1500),
        }
    }

    #[test]
    fn a_fetch_that_downloaded_something_reports_the_counts_and_the_duration() {
        let line = summary(2, 0, 5).line(false).expect("a download is always reported");

        assert_eq!(
            line, "5 dependencies, 2 downloaded, 3 up-to-date, 0 pruned in 1.50s",
            "the duration closes the line, as it does on build, check and test"
        );
    }

    #[test]
    fn a_fetch_that_only_pruned_is_still_reported() {
        assert!(
            summary(0, 1, 5)
                .line(false)
                .is_some_and(|line| line.ends_with("in 1.50s")),
            "deleting from the cache is work the user asked about, so it gets a line"
        );
    }

    #[test]
    fn a_warm_cache_reports_the_duration_on_the_up_to_date_line() {
        let line = summary(0, 0, 5)
            .line(false)
            .expect("a warm fetch still says what it found");

        assert_eq!(
            line, "all 5 dependencies up-to-date in 1.50s",
            "the short line is the one a warm cache prints, so it needs the duration too"
        );
    }

    #[test]
    fn a_project_with_no_dependencies_prints_nothing() {
        assert!(
            summary(0, 0, 0).line(false).is_none(),
            "there is no elapsed time worth reporting for a fetch that had nothing to do"
        );
    }

    #[test]
    fn verbose_reports_the_full_counts_even_when_nothing_happened() {
        assert_eq!(
            summary(0, 0, 5).line(true),
            Some("5 dependencies, 0 downloaded, 5 up-to-date, 0 pruned in 1.50s".to_string()),
            "-v asks for the breakdown, which the short line does not carry"
        );
    }
}
