//! Operation: resolve all dependencies and regenerate Kargo.lock.

use std::collections::HashMap;
use std::path::Path;

use kargo_core::lockfile::Lockfile;
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use kargo_maven::download;
use kargo_resolver::resolver;
use kargo_util::ui;

use crate::ops_fetch::resolution_to_lockfile_packages;

/// Force re-resolve all dependencies and regenerate `Kargo.lock`.
pub async fn lock(project_root: &Path, verbose: bool) -> miette::Result<()> {
    use kargo_util::ui::{spinner, status};

    let manifest_path = project_root.join("Kargo.toml");
    let manifest = Manifest::from_path(&manifest_path)?;
    let repos = resolver::build_repos(&manifest);
    let cache = LocalCache::shared(project_root);

    let sp = spinner("Resolving dependencies...");
    let client = download::build_client()?;

    // `lockfile: None` on purpose: `kargo lock` exists to rebuild the file,
    // so taking its own fast-path would make it a no-op.
    let result = resolver::resolve(&resolver::Request {
        manifest: &manifest,
        repos: &repos,
        cache: &cache,
        lockfile: None,
        client: &client,
    })
    .await?;
    sp.finish_and_clear();

    if !result.conflicts.is_empty() && verbose {
        ui::diagnostic(result.conflicts.to_string().trim_end());
    }

    let jar_entries: Vec<_> = result
        .artifacts
        .iter()
        .filter_map(|artifact| {
            cache
                .get_jar(&artifact.group, &artifact.artifact, &artifact.version, None)
                .map(|jar_path| {
                    let key = format!("{}:{}:{}", artifact.group, artifact.artifact, artifact.version);
                    (key, jar_path)
                })
        })
        .collect();

    let checksums: HashMap<String, String> = std::thread::scope(|s| {
        let handles: Vec<_> = jar_entries
            .iter()
            .map(|(key, jar_path)| {
                let key = key.clone();
                let jar_path = jar_path.clone();
                s.spawn(move || {
                    kargo_util::hash::sha256_file_streaming(&jar_path)
                        .ok()
                        .map(|hash| (key, hash))
                })
            })
            .collect();

        handles
            .into_iter()
            .filter_map(|h| h.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });

    // `kargo lock` fetches nothing, so it learns nothing new about where a jar
    // came from; what the previous lockfile recorded is carried forward and
    // anything else is left unsaid rather than guessed at (kargo#185).
    let sources = crate::ops_fetch::previous_sources(crate::load_lockfile(project_root).as_ref());
    let lock_packages = resolution_to_lockfile_packages(&result, &checksums, &sources);
    let lockfile = Lockfile::generate(lock_packages);
    let lockfile_path = project_root.join("Kargo.lock");
    lockfile.write_to(&lockfile_path)?;

    status("Resolved", &format!("{} dependencies", result.artifacts.len()));

    Ok(())
}
