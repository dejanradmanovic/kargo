//! Operation: update direct dependencies to their latest compatible versions.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use kargo_core::manifest::Manifest;
use kargo_maven::download;
use kargo_maven::metadata;
use kargo_resolver::resolver;
use kargo_resolver::version::MavenVersion;
use kargo_util::ui;
use toml_edit::{DocumentMut, Item, Value};

/// How many metadata requests to have in flight at once.
const MAX_CONCURRENT_CHECKS: usize = 8;

/// Options for `kargo update`.
#[derive(Default)]
pub struct UpdateOptions {
    /// Allow major version bumps.
    pub major: bool,
    /// Only update a specific dependency (artifact name or group:artifact).
    pub dep: Option<String>,
    /// Dry-run: show what would be updated without changing files.
    pub dry_run: bool,
}

/// One dependency that has a newer version available.
pub struct UpdateEntry {
    /// The key this dependency is written under in `Kargo.toml`.
    pub key: String,
    /// Maven group id.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The version the manifest declares today.
    pub old_version: String,
    /// The version it will be moved to.
    pub new_version: String,
    /// Which manifest section it came from: `dependencies`,
    /// `dev-dependencies`, `package.kotlin`, or `target.<name>`.
    pub section: String,
}

/// Whether `--dep <filter>` selects this dependency.
///
/// Accepts the manifest key, the bare artifact name, or a full
/// `group:artifact` coordinate.
pub fn dep_filter_matches(filter: &str, toml_key: &str, group: &str, artifact: &str) -> bool {
    filter == toml_key || filter == artifact || filter == format!("{group}:{artifact}")
}

/// Render the one-line-per-update report.
pub fn render_updates(updates: &[UpdateEntry], dry_run: bool) -> Vec<String> {
    let verb = if dry_run { "would update" } else { "updated" };
    updates
        .iter()
        .map(|u| {
            let label = if u.section == "package.kotlin" {
                "kotlin".to_string()
            } else {
                format!("{}:{}", u.group, u.artifact)
            };
            format!(
                "{} {} {} -> {} [{}]",
                verb, label, u.old_version, u.new_version, u.section
            )
        })
        .collect()
}

/// Write the new versions into a parsed `Kargo.toml`.
///
/// `toml_edit` preserves comments and formatting, so the document is edited in
/// place rather than re-serialized from the manifest types. An entry whose
/// section is not one this understands is skipped: writing it to the wrong key
/// would be worse than leaving it alone.
pub fn apply_updates(doc: &mut DocumentMut, updates: &[UpdateEntry]) {
    for u in updates {
        let coord = format!("{}:{}:{}", u.group, u.artifact, u.new_version);
        match u.section.as_str() {
            "package.kotlin" => {
                doc["package"]["kotlin"] = Item::Value(Value::from(u.new_version.clone()));
            }
            "dependencies" => {
                doc["dependencies"][&u.key] = Item::Value(Value::from(coord));
            }
            "dev-dependencies" => {
                doc["dev-dependencies"][&u.key] = Item::Value(Value::from(coord));
            }
            s if s.starts_with("target.") => {
                let target = &s["target.".len()..];
                doc["target"][target]["dependencies"][&u.key] = Item::Value(Value::from(coord));
            }
            _ => {}
        }
    }
}

/// A dependency a check could move, as the manifest declares it.
///
/// These five always travel together, and the `section` is what decides where
/// a new version is written back -- a candidate without it could be applied to
/// the wrong manifest key.
struct Candidate {
    /// The key this dependency is written under in `Kargo.toml`.
    key: String,
    group: String,
    artifact: String,
    version: String,
    /// `dependencies`, `dev-dependencies`, `package.kotlin`, or `target.<name>`.
    section: String,
}

/// Update dependencies in `Kargo.toml` to their latest versions, then re-resolve.
pub async fn update(project_root: &Path, opts: &UpdateOptions) -> miette::Result<()> {
    let manifest_path = project_root.join("Kargo.toml");
    let manifest = Manifest::from_path(&manifest_path)?;

    let spinner = ui::spinner("Checking for updates...");
    let updates = find_updates(&manifest, opts).await?;
    spinner.finish_and_clear();

    if updates.is_empty() {
        ui::status("Updated", "all dependencies at latest compatible version");
        return Ok(());
    }

    for line in render_updates(&updates, opts.dry_run) {
        ui::note(&line);
    }
    if opts.dry_run {
        return Ok(());
    }

    rewrite_manifest(&manifest_path, &updates)?;

    ui::status("Resolving", "dependencies");
    crate::ops_fetch::fetch(project_root, false).await?;

    ui::status_success("Updated", &format!("{} dependencies", updates.len()));
    Ok(())
}

/// Ask every candidate's repositories what the newest acceptable version is.
///
/// One request per dependency, run concurrently under a semaphore: they are
/// independent and network-bound, and a project can declare dozens.
async fn find_updates(manifest: &Manifest, opts: &UpdateOptions) -> miette::Result<Vec<UpdateEntry>> {
    let repos = resolver::build_repos(manifest);
    let client = download::build_client()?;
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_CHECKS));
    let mut tasks = JoinSet::new();

    for candidate in candidates(manifest, opts) {
        let repos = repos.clone();
        let client = client.clone();
        let permit = semaphore.clone();
        let allow_major = opts.major;

        tasks.spawn(async move {
            // Deliberately terse: the semaphore lives as long as this
            // function, so acquiring only fails once something closes it, and
            // nothing does. An unreachable arm does not earn a built message.
            let _permit = permit
                .acquire()
                .await
                .map_err(|_| miette::miette!("the update check was cancelled"))?;
            newer_version(&client, &repos, candidate, allow_major).await
        });
    }

    let mut updates = Vec::new();
    while let Some(finished) = tasks.join_next().await {
        match finished {
            Ok(Ok(Some(entry))) => updates.push(entry),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(miette::miette!("Background task failed: {}", e)),
        }
    }
    Ok(updates)
}

/// The dependencies this invocation should check, `--dep` applied.
///
/// The Kotlin version from `[package]` is checked alongside the declared
/// dependencies, since it is upgraded the same way.
fn candidates(manifest: &Manifest, opts: &UpdateOptions) -> Vec<Candidate> {
    let mut candidates: Vec<Candidate> = collect_updatable_deps(manifest)
        .into_iter()
        .map(|(key, group, artifact, version, section)| Candidate {
            key,
            group,
            artifact,
            version,
            section,
        })
        .collect();

    candidates.push(Candidate {
        key: "kotlin".to_string(),
        group: "org.jetbrains.kotlin".to_string(),
        artifact: "kotlin-stdlib".to_string(),
        version: manifest.package.kotlin.clone(),
        section: "package.kotlin".to_string(),
    });

    match opts.dep.as_deref() {
        Some(filter) => candidates
            .into_iter()
            .filter(|c| dep_filter_matches(filter, &c.key, &c.group, &c.artifact))
            .collect(),
        None => candidates,
    }
}

/// The newest acceptable version from the first repository that knows the
/// artifact, or `None` when it is already current.
///
/// A repository that has never heard of the artifact is skipped; the first one
/// that answers settles it, because that is the one resolution will use.
async fn newer_version(
    client: &reqwest::Client,
    repos: &[kargo_maven::repository::MavenRepository],
    candidate: Candidate,
    allow_major: bool,
) -> miette::Result<Option<UpdateEntry>> {
    for repo in repos {
        let url = repo.metadata_url(&candidate.group, &candidate.artifact);
        let Some(xml) = download::download_text(client, repo, &url).await? else {
            continue;
        };

        let Ok(meta) = metadata::parse_metadata(&xml) else {
            break;
        };
        let best = find_best_update(
            &candidate.version,
            &meta.release.or(meta.latest),
            &meta.versions,
            allow_major,
        );
        return Ok(best.map(|new_version| UpdateEntry {
            key: candidate.key,
            group: candidate.group,
            artifact: candidate.artifact,
            old_version: candidate.version,
            new_version,
            section: candidate.section,
        }));
    }
    Ok(None)
}

/// Write the new versions back, preserving the file's comments and layout.
fn rewrite_manifest(manifest_path: &Path, updates: &[UpdateEntry]) -> miette::Result<()> {
    let content = std::fs::read_to_string(manifest_path).map_err(|e| kargo_util::errors::KargoError::Manifest {
        message: format!("Failed to read Kargo.toml: {e}"),
    })?;

    let mut doc: DocumentMut = content.parse().map_err(|e| kargo_util::errors::KargoError::Manifest {
        message: format!("Failed to parse Kargo.toml: {e}"),
    })?;

    apply_updates(&mut doc, updates);
    std::fs::write(manifest_path, doc.to_string()).map_err(kargo_util::errors::KargoError::Io)?;
    Ok(())
}

/// Select the best version to update to.
///
/// Without `--major`, stays within the same major version.
/// Prefers the release/latest marker, falls back to the highest from the versions list.
fn find_best_update(current: &str, release: &Option<String>, versions: &[String], allow_major: bool) -> Option<String> {
    let current_v = MavenVersion::parse(current);
    let current_major: Option<u64> = current.split('.').next().and_then(|s| s.parse().ok());

    // Filter to candidates that are greater than current
    let mut candidates: Vec<(&str, MavenVersion)> = versions
        .iter()
        .filter_map(|v| {
            if is_prerelease(v) {
                return None;
            }
            let mv = MavenVersion::parse(v);
            if mv > current_v {
                Some((v.as_str(), mv))
            } else {
                None
            }
        })
        .collect();

    if !allow_major {
        if let Some(cm) = current_major {
            candidates.retain(|(v, _)| {
                v.split('.')
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(|m| m == cm)
                    .unwrap_or(false)
            });
        }
    }

    // Also consider release/latest marker if it passes filters
    if let Some(ref r) = release {
        let rv = MavenVersion::parse(r);
        if rv > current_v {
            let passes_major = allow_major
                || current_major.is_none_or(|cm| {
                    r.split('.')
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .map(|m| m == cm)
                        .unwrap_or(false)
                });
            let not_prerelease = !is_prerelease(r);
            if passes_major && not_prerelease {
                candidates.push((r.as_str(), rv));
            }
        }
    }

    candidates.sort_by(|a, b| b.1.cmp(&a.1));
    candidates.first().map(|(v, _)| v.to_string())
}

/// Collect updatable direct dependencies: `(toml_key, group, artifact, version, section)`.
fn collect_updatable_deps(manifest: &Manifest) -> Vec<(String, String, String, String, String)> {
    use kargo_core::dependency::{Dependency, MavenCoordinate};

    let mut deps = Vec::new();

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

    for (key, dep) in &manifest.dependencies {
        if let Some((g, a, v)) = extract(dep) {
            deps.push((key.clone(), g, a, v, "dependencies".to_string()));
        }
    }
    for (key, dep) in &manifest.dev_dependencies {
        if let Some((g, a, v)) = extract(dep) {
            deps.push((key.clone(), g, a, v, "dev-dependencies".to_string()));
        }
    }
    for (target_name, target_deps) in &manifest.target {
        for (key, dep) in &target_deps.dependencies {
            if let Some((g, a, v)) = extract(dep) {
                deps.push((key.clone(), g, a, v, format!("target.{target_name}")));
            }
        }
    }

    deps
}

fn is_prerelease(version: &str) -> bool {
    let lower = version.to_lowercase();
    lower.contains("-snapshot")
        || lower.contains("-alpha")
        || lower.contains("-beta")
        || lower.contains("-rc")
        || lower.contains("-dev")
        || lower.contains("-eap")
        || lower.contains("-m")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_update_whose_filter_matches_nothing_reports_up_to_date() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::fs::write(
            tmp.path().join("Kargo.toml"),
            "[package]
name = \"demo\"
version = \"0.1.0\"
kotlin = \"2.3.0\"
             [dependencies]
guava = \"com.google.guava:guava:33.0.0\"
",
        )
        .expect("the temp dir is writable");

        // No candidate survives the filter, so nothing is requested and the
        // manifest is never rewritten -- the whole command runs offline.
        update(tmp.path(), &options(Some("nonexistent")))
            .await
            .expect("finding nothing to update is a success");

        let after = std::fs::read_to_string(tmp.path().join("Kargo.toml")).expect("the manifest is readable");
        assert!(
            after.contains("guava:33.0.0"),
            "a run that found no updates must leave the manifest alone, got:
{after}"
        );
    }

    #[tokio::test]
    async fn an_update_without_a_manifest_names_the_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let err = update(tmp.path(), &options(None))
            .await
            .expect_err("there is no project to update");

        assert!(
            format!("{err:?}").contains("Kargo.toml"),
            "the error has to name what is missing, got: {err:?}"
        );
    }

    #[tokio::test]
    async fn a_candidate_with_no_repositories_to_ask_reports_no_update() {
        let client = kargo_maven::download::build_client().expect("a client can be built");

        let outcome = newer_version(
            &client,
            &[],
            Candidate {
                key: "guava".into(),
                group: "com.google.guava".into(),
                artifact: "guava".into(),
                version: "33.0.0".into(),
                section: "dependencies".into(),
            },
            false,
        )
        .await
        .expect("having nowhere to ask is not a failure");

        assert!(
            outcome.is_none(),
            "with no repository to answer, the version stands rather than being reported as stale"
        );
    }

    #[tokio::test]
    async fn a_filter_matching_nothing_checks_nothing_at_all() {
        let manifest = manifest(
            "[dependencies]
guava = \"com.google.guava:guava:33.0.0\"
",
        );

        let updates = find_updates(&manifest, &options(Some("nonexistent")))
            .await
            .expect("checking nothing is not a failure");

        assert!(
            updates.is_empty(),
            "a filter naming nothing must reach no repository, which is also why this test needs none"
        );
    }

    fn options(dep: Option<&str>) -> UpdateOptions {
        UpdateOptions {
            dep: dep.map(Into::into),
            ..UpdateOptions::default()
        }
    }

    #[test]
    fn the_kotlin_version_is_always_a_candidate() {
        let manifest = manifest("");

        let candidates = candidates(&manifest, &options(None));

        assert!(
            candidates.iter().any(|c| c.section == "package.kotlin"),
            "the compiler version is upgraded the same way a dependency is, so it is checked too"
        );
    }

    #[test]
    fn every_declared_dependency_becomes_a_candidate_with_its_section() {
        let manifest = manifest(
            "[dependencies]\nguava = \"com.google.guava:guava:33.0.0\"\n\
             [dev-dependencies]\nmockk = \"io.mockk:mockk:1.13.0\"\n",
        );

        let candidates = candidates(&manifest, &options(None));
        let sections: Vec<&str> = candidates.iter().map(|c| c.section.as_str()).collect();

        assert!(
            sections.contains(&"dependencies"),
            "a candidate without its section would be written back to the wrong key"
        );
        assert!(sections.contains(&"dev-dependencies"));
    }

    #[test]
    fn the_dep_filter_narrows_the_candidates_to_one() {
        let manifest = manifest(
            "[dependencies]\nguava = \"com.google.guava:guava:33.0.0\"\n\
             okhttp = \"com.squareup.okhttp3:okhttp:4.12.0\"\n",
        );

        let candidates = candidates(&manifest, &options(Some("guava")));

        assert_eq!(candidates.len(), 1, "`--dep guava` checks guava and nothing else");
        assert_eq!(candidates[0].artifact, "guava");
    }

    #[test]
    fn a_dep_filter_matching_nothing_leaves_no_candidates() {
        let manifest = manifest("[dependencies]\nguava = \"com.google.guava:guava:33.0.0\"\n");

        assert!(
            candidates(&manifest, &options(Some("nonexistent"))).is_empty(),
            "a filter naming nothing checks nothing rather than everything"
        );
    }

    #[test]
    fn rewriting_the_manifest_keeps_its_comments_and_layout() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("Kargo.toml");
        std::fs::write(
            &path,
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n\
             # keep this comment\n[dependencies]\nguava = \"com.google.guava:guava:33.0.0\"\n",
        )
        .expect("the temp dir is writable");

        rewrite_manifest(
            &path,
            &[UpdateEntry {
                key: "guava".into(),
                group: "com.google.guava".into(),
                artifact: "guava".into(),
                old_version: "33.0.0".into(),
                new_version: "34.0.0".into(),
                section: "dependencies".into(),
            }],
        )
        .expect("the manifest is writable");

        let written = std::fs::read_to_string(&path).expect("the manifest is readable");
        assert!(
            written.contains("guava:34.0.0"),
            "the new version has to reach the file, got:\n{written}"
        );
        assert!(
            written.contains("# keep this comment"),
            "the rewrite goes through toml_edit precisely so a user's comments survive"
        );
    }

    #[test]
    fn rewriting_an_unparseable_manifest_fails_without_touching_it() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("Kargo.toml");
        std::fs::write(&path, "[package\nname = broken").expect("the temp dir is writable");

        let err = rewrite_manifest(&path, &[]).expect_err("a manifest that does not parse cannot be rewritten");

        assert!(
            format!("{err:?}").contains("Kargo.toml"),
            "the error has to name the file, got: {err:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("the file is readable"),
            "[package\nname = broken",
            "a failed rewrite must leave the original intact rather than half-written"
        );
    }

    #[test]
    fn find_update_same_major() {
        let versions = vec![
            "1.6.0".to_string(),
            "1.7.0".to_string(),
            "1.8.0".to_string(),
            "2.0.0".to_string(),
        ];
        let best = find_best_update("1.7.0", &Some("2.0.0".to_string()), &versions, false);
        assert_eq!(best, Some("1.8.0".to_string()));
    }

    #[test]
    fn find_update_allow_major() {
        let versions = vec!["1.8.0".to_string(), "2.0.0".to_string(), "2.1.0".to_string()];
        let best = find_best_update("1.7.0", &Some("2.1.0".to_string()), &versions, true);
        assert_eq!(best, Some("2.1.0".to_string()));
    }

    #[test]
    fn no_update_available() {
        let versions = vec!["1.0.0".to_string(), "1.1.0".to_string()];
        let best = find_best_update("1.1.0", &Some("1.1.0".to_string()), &versions, false);
        assert_eq!(best, None);
    }

    #[test]
    fn skips_prerelease() {
        let versions = vec![
            "1.0.0".to_string(),
            "1.1.0-beta".to_string(),
            "1.1.0-RC1".to_string(),
            "1.2.0-SNAPSHOT".to_string(),
        ];
        let best = find_best_update("1.0.0", &None, &versions, false);
        assert_eq!(best, None);
    }

    #[test]
    fn find_update_uses_the_release_marker_when_the_version_list_is_empty() {
        // Some repositories publish `<release>` without a `<versions>` block,
        // so the marker is the only candidate there is.
        let best = find_best_update("1.0.0", &Some("1.4.0".to_string()), &[], false);
        assert_eq!(best, Some("1.4.0".to_string()));
    }

    #[test]
    fn find_update_ignores_a_release_marker_that_crosses_a_major() {
        let best = find_best_update("1.0.0", &Some("2.0.0".to_string()), &[], false);
        assert_eq!(
            best, None,
            "without --major a 2.x release is not an update this command applies"
        );
    }

    #[test]
    fn find_update_ignores_a_prerelease_release_marker() {
        let best = find_best_update("1.0.0", &Some("1.5.0-RC1".to_string()), &[], false);
        assert_eq!(
            best, None,
            "a repository whose release marker points at a prerelease must not \
             drag the project onto it"
        );
    }

    #[test]
    fn find_update_from_a_non_numeric_current_version_still_finds_one() {
        // `RELEASE` has no numeric major, so the same-major filter cannot apply
        // and every greater version stays a candidate.
        let versions = vec!["1.0.0".to_string(), "2.0.0".to_string()];
        let best = find_best_update("RELEASE", &None, &versions, false);
        assert_eq!(best, Some("2.0.0".to_string()));
    }

    #[test]
    fn find_update_picks_the_highest_candidate_regardless_of_list_order() {
        let versions = vec!["1.10.0".to_string(), "1.2.0".to_string(), "1.9.0".to_string()];
        let best = find_best_update("1.1.0", &None, &versions, false);
        assert_eq!(
            best,
            Some("1.10.0".to_string()),
            "versions are compared as Maven versions, not as strings"
        );
    }

    #[test]
    fn is_prerelease_recognises_every_marker_it_knows() {
        for version in [
            "1.0.0-SNAPSHOT",
            "1.0.0-alpha01",
            "1.0.0-beta",
            "1.0.0-rc1",
            "1.0.0-dev",
            "1.0.0-eap2",
            "1.0.0-M1",
        ] {
            assert!(
                is_prerelease(version),
                "`{version}` is not a version to update a project onto"
            );
        }
    }

    #[test]
    fn is_prerelease_is_case_insensitive() {
        assert!(is_prerelease("2.0.0-Beta3"));
        assert!(is_prerelease("2.0.0-RC"));
    }

    #[test]
    fn is_prerelease_is_false_for_a_plain_release() {
        for version in ["1.0.0", "2.3.0", "1.0.0.Final", "20231201"] {
            assert!(
                !is_prerelease(version),
                "`{version}` is a release and has to remain updatable"
            );
        }
    }

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the test manifest is valid TOML")
    }

    #[test]
    fn collect_updatable_deps_keeps_the_toml_key_it_has_to_write_back_to() {
        let manifest = manifest(
            r#"
[dependencies]
coroutines = "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0"

[dev-dependencies]
junit = "junit:junit:4.13.2"

[target.jvm.dependencies]
jvm-only = { group = "com.example", artifact = "jvm-lib", version = "1.0.0" }
"#,
        );

        let mut rows: Vec<(String, String, String)> = collect_updatable_deps(&manifest)
            .into_iter()
            .map(|(key, _, artifact, _, section)| (key, artifact, section))
            .collect();
        rows.sort();

        assert_eq!(
            rows,
            vec![
                (
                    "coroutines".to_string(),
                    "kotlinx-coroutines-core".to_string(),
                    "dependencies".to_string()
                ),
                ("junit".to_string(), "junit".to_string(), "dev-dependencies".to_string()),
                ("jvm-only".to_string(), "jvm-lib".to_string(), "target.jvm".to_string()),
            ],
            "the key and section are how the new version is written back, so an \
             entry that loses either cannot be updated"
        );
    }

    #[test]
    fn collect_updatable_deps_leaves_out_what_it_cannot_version() {
        let manifest = manifest(
            r#"
[dependencies]
from-catalog = { catalog = "coroutines" }
broken = "not-a-coordinate"

[ksp]
room = "androidx.room:room-compiler:2.6.1"
"#,
        );

        assert!(
            collect_updatable_deps(&manifest).is_empty(),
            "`kargo update` rewrites the three dependency sections only; a catalog \
             entry has no version here and a processor is pinned deliberately"
        );
    }
}
