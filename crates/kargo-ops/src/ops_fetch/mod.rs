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

    let pruned = cache.prune(&prune::keep_set(&manifest, &result, &cache));
    let lockfile = Lockfile::generate(resolution_to_lockfile_packages(&result, &checksums, &sources));
    lockfile.write_to(&lock_path)?;

    report(
        &Summary {
            total: result.artifacts.len(),
            downloaded: download_count,
            up_to_date: verified.up_to_date,
            pruned,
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
}

fn report(summary: &Summary, verbose: bool) {
    let Summary {
        total,
        downloaded,
        up_to_date,
        pruned,
    } = *summary;

    if downloaded > 0 || pruned > 0 || verbose {
        ui::status(
            "Fetched",
            &format!("{total} dependencies, {downloaded} downloaded, {up_to_date} up-to-date, {pruned} pruned"),
        );
    } else if total > 0 {
        ui::status("Fetched", &format!("all {total} dependencies up-to-date"));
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
