//! Downloading the jars a resolution needs but the cache does not have.

use std::collections::HashMap;
use std::sync::Arc;

use kargo_maven::cache::LocalCache;
use kargo_maven::download;
use kargo_maven::repository::Repository;
use kargo_resolver::resolver::ResolvedArtifact;
use kargo_util::hash::sha256_bytes;
use kargo_util::ui;
use reqwest::Client;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::cached::coord_key;

/// How many jars to download at once.
const MAX_CONCURRENT_DOWNLOADS: usize = 8;

/// What to fetch, and where from.
pub(super) struct Request<'a> {
    pub(super) artifacts: Vec<&'a ResolvedArtifact>,
    pub(super) repos: &'a [Repository],
    pub(super) cache: &'a LocalCache,
    pub(super) client: &'a Client,
}

/// What a download learned about one artifact.
pub(super) struct Fetched {
    /// The jar's SHA-256.
    pub(super) checksum: String,
    /// The repository that actually served it, which is the only place the
    /// lockfile's provenance can honestly come from (kargo#185).
    pub(super) source: String,
}

/// Download every missing jar, returning what each that arrived told us.
///
/// Downloads are network-bound and independent, so they run concurrently
/// under a semaphore rather than one at a time.
pub(super) async fn download_all(request: &Request<'_>, verbose: bool) -> miette::Result<HashMap<String, Fetched>> {
    if request.artifacts.is_empty() {
        return Ok(HashMap::new());
    }

    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
    let mut tasks = JoinSet::new();

    for artifact in &request.artifacts {
        let key = coord_key(artifact);
        let group = artifact.group.clone();
        let name = artifact.artifact.clone();
        let version = artifact.version.clone();
        let repos = request.repos.to_vec();
        let client = request.client.clone();
        let cache = request.cache.clone();
        let permit = semaphore.clone();

        tasks.spawn(async move {
            let _permit = permit.acquire().await;
            fetch_one(&client, &repos, &cache, (&group, &name, &version))
                .await
                .map(|fetched| fetched.map(|fetched| (key, fetched)))
        });
    }

    let mut checksums = HashMap::new();
    while let Some(finished) = tasks.join_next().await {
        match finished {
            Ok(Ok(Some((key, fetched)))) => {
                checksums.insert(key, fetched);
            }
            // Found in no repository. Reported below rather than failed on:
            // a resolution can name an artifact that publishes no jar.
            Ok(Ok(None)) => {}
            Ok(Err(e)) => return Err(e),
            Err(e) => {
                return Err(kargo_util::errors::KargoError::Network {
                    message: format!("download task failed: {e}"),
                }
                .into())
            }
        }
    }

    if verbose {
        warn_about_missing(&request.artifacts, &checksums);
    }
    Ok(checksums)
}

/// Try each repository in turn, caching the first jar that is found.
async fn fetch_one(
    client: &Client,
    repos: &[Repository],
    cache: &LocalCache,
    coord: (&str, &str, &str),
) -> miette::Result<Option<Fetched>> {
    let (group, name, version) = coord;

    // Said here rather than at the download, because this is the layer that
    // knows which coordinate is missing and which cache it is missing from.
    if kargo_util::net::offline() && !cache.has_artifact(group, name, version) {
        // Every directory, not just the store: since the cache became
        // machine-wide a lookup consults the shared store *and* the project's
        // own `.kargo/dependencies`, and naming one of two would send the
        // reader to populate a directory that was already searched.
        return Err(kargo_util::net::refuse(&format!("{group}:{name}:{version}"), &cache.searched()).into());
    }

    let mut failures = Vec::new();

    for repo in repos {
        let url = repo.jar_url(group, name, version, None);
        match download::artifact(client, repo, &url, &format!("{name}:{version}")).await {
            Ok(Some(data)) => {
                kargo_maven::checksum::verify(client, repo, &url, &data).await?;
                cache.put_jar(group, name, version, None, &data)?;
                return Ok(Some(Fetched {
                    checksum: sha256_bytes(&data),
                    source: repo.url.clone(),
                }));
            }
            // Not here, or here but unreachable: either way the next
            // repository gets a turn, and only a clean sweep is a failure
            // (kargo#183).
            Ok(None) => {}
            Err(e) => failures.push(format!("{}: {e}", repo.name)),
        }
    }

    if !failures.is_empty() {
        return Err(kargo_util::errors::KargoError::Network {
            message: format!(
                "no repository served {group}:{name}:{version} ({})",
                failures.join("; ")
            ),
        }
        .into());
    }

    Ok(None)
}

fn warn_about_missing(artifacts: &[&ResolvedArtifact], downloaded: &HashMap<String, Fetched>) {
    for artifact in artifacts {
        if downloaded.contains_key(&coord_key(artifact)) {
            continue;
        }
        ui::status_warn(
            "Warning",
            &format!(
                "JAR not found for {}:{}:{}",
                artifact.group, artifact.artifact, artifact.version
            ),
        );
    }
}
