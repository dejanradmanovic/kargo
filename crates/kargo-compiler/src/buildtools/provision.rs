//! Fetching the jars the Build Tools API needs.
//!
//! Two sources, because only one of them costs a download:
//!
//! - The **build-tools artifacts** come from Maven at the project's own Kotlin
//!   version. They are not in the Kotlin distribution: 2.3 shipped the API
//!   classes inside `kotlin-compiler.jar` and 2.4 does not ship them at all,
//!   and neither version has ever shipped an implementation.
//! - The **runtime libraries** come from the installed distribution's `lib/`,
//!   which is the same Kotlin version by construction and already on disk.
//!
//! The implementation needs the *embeddable* compiler rather than the
//! distribution's: the two differ by third-party relocation
//! (`org.jetbrains.kotlin.com.intellij` against plain `com.intellij`), and the
//! implementation is compiled against the relocated names. That is the one
//! large download here, once per Kotlin version.

use std::path::{Path, PathBuf};

use kargo_maven::cache::LocalCache;
use kargo_maven::repository::Repository;

use super::Toolchain;
use crate::plugins::ensure_maven_jar;

/// The group every build-tools artifact is published under.
const KOTLIN_GROUP: &str = "org.jetbrains.kotlin";

/// The artifact the shim is compiled against, and the first entry of the
/// implementation classpath.
const API_ARTIFACT: &str = "kotlin-build-tools-api";

/// Artifacts without which there is no backend at all.
const REQUIRED_ARTIFACTS: [&str; 3] = [
    "kotlin-build-tools-impl",
    "kotlin-compiler-embeddable",
    // The daemon execution policy reaches for `DaemonReportingTargets` here.
    // Without it a compile in the shim's own JVM is fine and one in a daemon
    // fails at class load, so the backend would run and never warm
    // (kargo#219).
    "kotlin-daemon-client",
];

/// Artifacts the implementation loads that not every Kotlin version publishes.
///
/// The set moves between releases -- `kotlin-build-tools-cri-impl` is 2.4 and
/// later, and asking 2.3 for it gets a 404 -- so one that is not published is
/// taken as one that version does not need. If that is wrong, the shim fails
/// at class load and says which class, which is reported as
/// [`Outcome::Unavailable`](super::Outcome::Unavailable) and falls back to
/// `kotlinc` rather than failing the build.
const OPTIONAL_ARTIFACTS: [&str; 4] = [
    "kotlin-build-tools-cri-impl",
    "kotlin-tooling-core",
    "kotlin-compiler-runner",
    "kotlin-daemon-embeddable",
];

/// Libraries the implementation loads that the distribution already carries.
///
/// By file name, because that is how they are named in `lib/`: the stdlib and
/// reflect are versionless there, and `annotations` carries the version of the
/// JetBrains annotations rather than Kotlin's.
const DISTRIBUTION_LIBRARIES: [&str; 4] = [
    "kotlin-stdlib.jar",
    "kotlin-reflect.jar",
    "annotations-13.0.jar",
    "kotlinx-coroutines-core-jvm.jar",
];

/// Where the stdlib sits in [`DISTRIBUTION_LIBRARIES`]. The shim's own
/// classpath needs it by itself, not just as part of the list.
const STDLIB: usize = 0;

/// What provisioning needs to know.
pub struct Request<'a> {
    /// Where artifacts are looked up and downloaded to.
    pub cache: &'a LocalCache,
    /// The repositories to fetch from, which are the project's own.
    pub repositories: &'a [Repository],
    /// The Kotlin version to provision for, which is the one being compiled
    /// with: the implementation and the compiler have to be one version.
    pub kotlin_version: &'a str,
    /// The installed distribution, whose `lib/` supplies the runtime libraries.
    pub kotlin_home: &'a Path,
    /// The JDK that builds the shim and runs it.
    pub jdk_home: &'a Path,
    /// The daemon to compile in, or `None` for the shim's own JVM.
    pub daemon: Option<super::Daemon>,
}

/// Every artifact the backend has provisioned for one Kotlin version, as the
/// cache identifies them.
///
/// Empty unless the API jar is already there, which is what makes this "what
/// this machine provisioned" rather than "what it would have to download".
/// `ops_fetch` reads it from both ends the way it reads the KSP and launcher
/// jars: nothing here is in any lockfile, so a prune that did not know about
/// it would delete the implementation -- 58MB of it -- immediately after the
/// build that fetched it (kargo#227).
pub fn provisioned_jars(kotlin_version: &str, cache: &LocalCache) -> Vec<(String, String, String)> {
    if cache
        .get_jar(KOTLIN_GROUP, API_ARTIFACT, kotlin_version, None)
        .is_none()
    {
        return Vec::new();
    }

    std::iter::once(&API_ARTIFACT)
        .chain(REQUIRED_ARTIFACTS.iter())
        .chain(OPTIONAL_ARTIFACTS.iter())
        .map(|artifact| {
            (
                KOTLIN_GROUP.to_string(),
                (*artifact).to_string(),
                kotlin_version.to_string(),
            )
        })
        .collect()
}

/// Provision the backend, or report why it cannot be.
///
/// The error is the caller's cue to fall back to `kotlinc` rather than fail the
/// build: an experimental backend that cannot be fetched must not be the reason
/// a build stops.
pub async fn ensure(request: Request<'_>) -> miette::Result<Toolchain> {
    let jars = jars(&request).await?;
    let shim = super::shim::ensure(request.jdk_home, &jars.api)?;

    Ok(Toolchain {
        java: kargo_toolchain::sdk::jdk_tool(request.jdk_home, "java"),
        // The shim calls the API directly, and the API is Kotlin, so the
        // stdlib has to be here too rather than only in the implementation
        // classloader the API builds for itself.
        launcher: vec![shim, jars.api, jars.stdlib],
        implementation: jars.implementation,
        daemon: request.daemon,
    })
}

/// The jars a toolchain is assembled from, before the shim is built.
#[derive(Debug)]
struct Jars {
    /// The API, which the shim is compiled and run against.
    api: PathBuf,
    /// The stdlib, which the shim's own classpath needs by itself.
    stdlib: PathBuf,
    /// Everything the API loads its implementation from.
    implementation: Vec<PathBuf>,
}

/// Collect every jar the backend needs, downloading what the cache lacks.
async fn jars(request: &Request<'_>) -> miette::Result<Jars> {
    let api = fetch(request, API_ARTIFACT).await?;

    let mut implementation = vec![api.clone()];
    for artifact in REQUIRED_ARTIFACTS {
        implementation.push(fetch(request, artifact).await?);
    }
    for artifact in OPTIONAL_ARTIFACTS {
        match fetch(request, artifact).await {
            Ok(jar) => implementation.push(jar),
            Err(e) => tracing::debug!("{artifact} is not published for this Kotlin version: {e}"),
        }
    }

    let libraries = distribution_libraries(request.kotlin_home)?;
    let stdlib = libraries[STDLIB].clone();
    implementation.extend(libraries);

    Ok(Jars {
        api,
        stdlib,
        implementation,
    })
}

/// One artifact from the cache, downloading it if this is the first build to
/// want it.
async fn fetch(request: &Request<'_>, artifact: &str) -> miette::Result<PathBuf> {
    let version = request.kotlin_version;
    if let Some(jar) = request.cache.get_jar(KOTLIN_GROUP, artifact, version, None) {
        return Ok(jar);
    }

    ensure_maven_jar(request.cache, request.repositories, (KOTLIN_GROUP, artifact, version))
        .await?
        .ok_or_else(|| {
            kargo_util::errors::KargoError::Resolution {
                message: format!("{KOTLIN_GROUP}:{artifact}:{version} is not in any configured repository"),
            }
            .into()
        })
}

/// The runtime libraries from the distribution's `lib/`.
fn distribution_libraries(kotlin_home: &Path) -> miette::Result<Vec<PathBuf>> {
    let lib = kotlin_home.join("lib");
    let mut jars = Vec::with_capacity(DISTRIBUTION_LIBRARIES.len());

    for name in DISTRIBUTION_LIBRARIES {
        let jar = lib.join(name);
        if !jar.is_file() {
            return Err(kargo_util::errors::KargoError::Toolchain {
                message: format!(
                    "the Kotlin distribution at {} does not carry {name}, which the \
                     build-tools backend loads",
                    kotlin_home.display()
                ),
            }
            .into());
        }
        jars.push(jar);
    }
    Ok(jars)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A distribution carrying every library but the named one.
    fn distribution(root: &Path, without: Option<&str>) -> PathBuf {
        let lib = root.join("lib");
        std::fs::create_dir_all(&lib).expect("the temp dir is writable");
        for name in DISTRIBUTION_LIBRARIES {
            if Some(name) == without {
                continue;
            }
            std::fs::write(lib.join(name), b"jar").expect("the temp dir is writable");
        }
        root.to_path_buf()
    }

    #[test]
    fn the_distribution_libraries_are_found_in_lib() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let home = distribution(tmp.path(), None);

        let jars = distribution_libraries(&home).expect("every library is present");

        assert_eq!(
            jars.len(),
            DISTRIBUTION_LIBRARIES.len(),
            "each one is loaded by the implementation, so a short list fails at class load"
        );
        assert!(jars.iter().all(|jar| jar.is_file()), "each has to be a real file");
    }

    #[test]
    fn a_distribution_missing_a_library_is_reported_by_name() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let home = distribution(tmp.path(), Some("kotlin-reflect.jar"));

        let err = distribution_libraries(&home).expect_err("the backend cannot load without it");

        // A short token: miette wraps the rendered message, which splits a
        // long file name across lines.
        assert!(
            format!("{err:?}").contains("reflect"),
            "the message has to name the jar, since the fix is distribution-specific: {err:?}"
        );
    }

    /// A cache holding every artifact for `version`, so collecting the jars
    /// needs no repository.
    fn seeded(root: &Path, version: &str) -> LocalCache {
        let cache = LocalCache::new(root);
        for artifact in std::iter::once(&API_ARTIFACT)
            .chain(REQUIRED_ARTIFACTS.iter())
            .chain(OPTIONAL_ARTIFACTS.iter())
        {
            cache
                .put_jar(KOTLIN_GROUP, artifact, version, None, b"jar")
                .expect("the temp cache is writable");
        }
        cache
    }

    fn request<'a>(cache: &'a LocalCache, kotlin_home: &'a Path, version: &'a str) -> Request<'a> {
        Request {
            cache,
            // Empty on purpose: every jar is cached, so a fetch that reached
            // for a repository would have nowhere to go, and the test would
            // fail rather than quietly download.
            repositories: &[],
            kotlin_version: version,
            kotlin_home,
            jdk_home: kotlin_home,
            daemon: None,
        }
    }

    #[tokio::test]
    async fn a_fully_cached_backend_is_assembled_without_a_repository() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = seeded(&tmp.path().join("cache"), "2.4.21");
        let home = distribution(&tmp.path().join("kotlin"), None);

        let jars = jars(&request(&cache, &home, "2.4.21"))
            .await
            .expect("every jar is on disk");

        assert_eq!(
            jars.implementation.len(),
            1 + REQUIRED_ARTIFACTS.len() + OPTIONAL_ARTIFACTS.len() + DISTRIBUTION_LIBRARIES.len(),
            "the API loads its implementation from this list, so a short one fails at class load"
        );
        assert_eq!(
            jars.implementation.first(),
            Some(&jars.api),
            "the API comes first, ahead of the implementation that implements it"
        );
        assert!(
            jars.stdlib.ends_with("kotlin-stdlib.jar"),
            "the shim's own classpath needs the stdlib by itself: {}",
            jars.stdlib.display()
        );
    }

    #[tokio::test]
    async fn an_artifact_this_version_does_not_publish_is_skipped() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = LocalCache::new(&tmp.path().join("cache"));
        for artifact in std::iter::once(&API_ARTIFACT).chain(REQUIRED_ARTIFACTS.iter()) {
            cache
                .put_jar(KOTLIN_GROUP, artifact, "2.4.21", None, b"jar")
                .expect("the temp cache is writable");
        }
        let home = distribution(&tmp.path().join("kotlin"), None);

        let jars = jars(&request(&cache, &home, "2.4.21"))
            .await
            .expect("the optional artifacts are optional");

        assert_eq!(
            jars.implementation.len(),
            1 + REQUIRED_ARTIFACTS.len() + DISTRIBUTION_LIBRARIES.len(),
            "2.3 does not publish cri-impl, so asking for it must not end the provision"
        );
    }

    #[tokio::test]
    async fn a_missing_required_artifact_stops_the_provision() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = LocalCache::new(&tmp.path().join("cache"));
        let home = distribution(&tmp.path().join("kotlin"), None);

        let err = jars(&request(&cache, &home, "2.4.21"))
            .await
            .expect_err("nothing is cached and there is no repository to ask");

        // A short token: miette wraps the rendered message, which splits a
        // long coordinate across lines.
        assert!(
            format!("{err:?}").contains("build-tools"),
            "the first thing missing is what the fallback warning should name: {err:?}"
        );
    }

    #[tokio::test]
    async fn a_distribution_without_the_runtime_libraries_stops_the_provision() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = seeded(&tmp.path().join("cache"), "2.4.21");
        let home = distribution(&tmp.path().join("kotlin"), Some("kotlinx-coroutines-core-jvm.jar"));

        let err = jars(&request(&cache, &home, "2.4.21"))
            .await
            .expect_err("the implementation loads coroutines");

        assert!(
            format!("{err:?}").contains("coroutines"),
            "a jar the distribution lacks is named, since the fix depends on which: {err:?}"
        );
    }

    #[test]
    fn nothing_is_claimed_as_provisioned_before_the_api_jar_is_there() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = LocalCache::new(tmp.path());

        assert!(
            provisioned_jars("2.4.21", &cache).is_empty(),
            "a machine that never ran the backend has nothing for a prune to keep"
        );
    }

    #[test]
    fn a_provisioned_version_names_every_jar_it_loads() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let cache = LocalCache::new(tmp.path());
        cache
            .put_jar(KOTLIN_GROUP, API_ARTIFACT, "2.4.21", None, b"jar")
            .expect("the temp cache is writable");

        let coords = provisioned_jars("2.4.21", &cache);

        assert_eq!(
            coords.len(),
            1 + REQUIRED_ARTIFACTS.len() + OPTIONAL_ARTIFACTS.len(),
            "a jar left out of the keep set is one a prune deletes and the next build re-downloads"
        );
        assert!(
            coords.iter().all(|(_, _, version)| version == "2.4.21"),
            "only this version is kept; another project's is not this project's to keep"
        );
    }

    #[test]
    fn no_artifact_is_fetched_twice() {
        for artifact in REQUIRED_ARTIFACTS.iter().chain(OPTIONAL_ARTIFACTS.iter()) {
            assert_ne!(
                *artifact, API_ARTIFACT,
                "the api jar is added once, ahead of the implementation; listing it again would \
                 put two copies on the classloader"
            );
            assert!(
                !(REQUIRED_ARTIFACTS.contains(artifact) && OPTIONAL_ARTIFACTS.contains(artifact)),
                "{artifact} cannot be both required and optional"
            );
        }
    }
}
