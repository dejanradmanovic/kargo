//! Operation: check for outdated direct dependencies.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use reqwest::Client;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use kargo_core::dependency::{Dependency, MavenCoordinate};
use kargo_core::manifest::Manifest;
use kargo_maven::download;
use kargo_maven::metadata;
use kargo_maven::repository::Repository;
use kargo_resolver::resolver;
use kargo_resolver::version;
use kargo_util::ui;

/// Options for `kargo outdated`.
#[derive(Default)]
pub struct OutdatedOptions {
    /// Include major version bumps.
    pub major: bool,
}

/// A single outdated dependency entry.
struct OutdatedEntry {
    group: String,
    artifact: String,
    current: String,
    latest: String,
    is_major: bool,
    section: String,
}

/// One dependency to check, and the section it was declared in.
struct Declared {
    group: String,
    artifact: String,
    version: String,
    section: String,
}

impl Declared {
    /// The entry to report, if `latest` is newer than what is declared.
    fn outdated_by(&self, latest: &str) -> Option<OutdatedEntry> {
        let newer = version::Version::parse(latest) > version::Version::parse(&self.version);
        if !newer {
            return None;
        }

        Some(OutdatedEntry {
            group: self.group.clone(),
            artifact: self.artifact.clone(),
            current: self.version.clone(),
            latest: latest.to_string(),
            is_major: is_major_bump(&self.version, latest),
            section: self.section.clone(),
        })
    }
}

/// Check direct dependencies for available updates and print a report.
pub async fn outdated(project_root: &Path, opts: &OutdatedOptions) -> miette::Result<()> {
    let started = Instant::now();
    let manifest = Manifest::from_path(&project_root.join("Kargo.toml"))?;
    let sp = ui::spinner("Checking for outdated dependencies...");

    let entries = check_all(&manifest).await?;
    sp.finish_and_clear();

    if entries.is_empty() {
        ui::status(
            "Outdated",
            &format!("all dependencies are up to date in {}", ui::elapsed(started.elapsed())),
        );
        return Ok(());
    }

    // The table goes to stdout for a caller to pipe; the closing line is this
    // command's own, on stderr, and carries the duration like every other.
    for line in render_report(&entries, opts.major) {
        ui::data(&line);
    }
    ui::status(
        "Outdated",
        &format!(
            "{} newer version(s) found in {}",
            entries.len(),
            ui::elapsed(started.elapsed())
        ),
    );
    Ok(())
}

/// Query the metadata for every declared version, eight requests at a time.
async fn check_all(manifest: &Manifest) -> miette::Result<Vec<OutdatedEntry>> {
    let repos = resolver::build_repos(manifest);
    let client = download::build_client()?;
    let semaphore = Arc::new(Semaphore::new(8));

    let mut declared = declared_deps(manifest);
    // The Kotlin version is as much a version to keep current as a declared
    // dependency, and `kotlin-stdlib` is the artifact that publishes it.
    declared.push(Declared {
        group: "org.jetbrains.kotlin".to_string(),
        artifact: "kotlin-stdlib".to_string(),
        version: manifest.package.kotlin.clone(),
        section: "package.kotlin".to_string(),
    });

    let mut join_set = JoinSet::new();
    for dependency in declared {
        let repos = repos.clone();
        let client = client.clone();
        let sem = semaphore.clone();

        join_set.spawn(async move {
            let _permit = sem.acquire().await.map_err(|_| {
                miette::miette!(
                    "the outdated check was cancelled before {}:{}",
                    dependency.group,
                    dependency.artifact
                )
            })?;
            newer_release(&client, &repos, &dependency).await
        });
    }

    gather(join_set).await
}

/// The newer release of one dependency, if there is one.
///
/// The first repository that answers decides: a dependency resolves from one
/// repository, so a later one's metadata describes a different artifact.
async fn newer_release(
    client: &Client,
    repos: &[Repository],
    dependency: &Declared,
) -> miette::Result<Option<OutdatedEntry>> {
    for repo in repos {
        let url = repo.metadata_url(&dependency.group, &dependency.artifact);
        let Some(xml) = download::text(client, repo, &url).await? else {
            continue;
        };
        return Ok(advertised_release(&xml).and_then(|latest| dependency.outdated_by(&latest)));
    }

    Ok(None)
}

/// The release a metadata document advertises.
///
/// `release` over `latest`, because `latest` can name a snapshot that nobody
/// should be told to upgrade to.
fn advertised_release(xml: &str) -> Option<String> {
    let meta = metadata::parse(xml).ok()?;
    meta.release.or(meta.latest)
}

/// Drain the fan-out, failing on the first query that failed.
async fn gather(mut join_set: JoinSet<miette::Result<Option<OutdatedEntry>>>) -> miette::Result<Vec<OutdatedEntry>> {
    let mut entries = Vec::new();

    while let Some(result) = join_set.join_next().await {
        match result {
            Ok(Ok(Some(entry))) => entries.push(entry),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(miette::miette!("Background task failed: {}", e)),
        }
    }

    Ok(entries)
}

/// Render the report table, header included.
///
/// `include_major` mirrors `--major`: a major bump is listed only when it is
/// asked for, because applying one is not a routine update.
fn render_report(entries: &[OutdatedEntry], include_major: bool) -> Vec<String> {
    let mut lines = vec![
        format!("{:<50} {:<15} {:<15} Section", "Dependency", "Current", "Latest"),
        "-".repeat(90),
    ];

    for entry in entries {
        if !include_major && entry.is_major {
            continue;
        }
        let name = if entry.section == "package.kotlin" {
            "kotlin".to_string()
        } else {
            format!("{}:{}", entry.group, entry.artifact)
        };
        let marker = if entry.is_major { " (major)" } else { "" };
        lines.push(format!(
            "{:<50} {:<15} {:<15} {}{}",
            name, entry.current, entry.latest, entry.section, marker
        ));
    }

    lines
}

/// Every dependency the manifest declares, labelled with its section.
///
/// A catalog reference is skipped: its version lives in the catalog, so the
/// manifest has nothing here to compare against.
fn declared_deps(manifest: &Manifest) -> Vec<Declared> {
    let mut sections: Vec<(String, &BTreeMap<String, Dependency>)> = vec![
        ("dependencies".to_string(), &manifest.dependencies),
        ("dev-dependencies".to_string(), &manifest.dev_dependencies),
    ];
    sections.extend(
        manifest
            .target
            .iter()
            .map(|(name, target)| (format!("target.{name}"), &target.dependencies)),
    );
    sections.push(("ksp".to_string(), &manifest.ksp));
    sections.push(("kapt".to_string(), &manifest.kapt));

    let mut declared = Vec::new();
    for (section, deps) in sections {
        for dep in deps.values() {
            if let Some((group, artifact, version)) = coordinate(dep) {
                declared.push(Declared {
                    group,
                    artifact,
                    version,
                    section: section.clone(),
                });
            }
        }
    }
    declared
}

/// The coordinate a declaration names, in either of the two spelled-out forms.
fn coordinate(dep: &Dependency) -> Option<(String, String, String)> {
    match dep {
        Dependency::Short(s) => {
            let coord = MavenCoordinate::parse(s)?;
            Some((coord.group_id, coord.artifact_id, coord.version))
        }
        Dependency::Detailed(d) => Some((d.group.clone(), d.artifact.clone(), d.version.clone())),
        Dependency::Catalog(_) => None,
    }
}

/// Quick heuristic: check if the first numeric segment differs.
fn is_major_bump(current: &str, latest: &str) -> bool {
    let c_major = current.split('.').next().and_then(|s| s.parse::<u64>().ok());
    let l_major = latest.split('.').next().and_then(|s| s.parse::<u64>().ok());
    match (c_major, l_major) {
        (Some(c), Some(l)) => c != l,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(body: &str) -> Manifest {
        Manifest::parse_toml(&format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
        ))
        .expect("the test manifest is valid TOML")
    }

    fn entry(section: &str, is_major: bool) -> OutdatedEntry {
        OutdatedEntry {
            group: "com.example".into(),
            artifact: "lib".into(),
            current: "1.0.0".into(),
            latest: if is_major { "2.0.0".into() } else { "1.1.0".into() },
            is_major,
            section: section.into(),
        }
    }

    fn declared(version: &str) -> Declared {
        Declared {
            group: "org.jetbrains.kotlinx".to_string(),
            artifact: "kotlinx-coroutines-core".to_string(),
            version: version.to_string(),
            section: "dependencies".to_string(),
        }
    }

    #[test]
    fn a_newer_release_is_reported_with_the_section_it_was_declared_in() {
        let entry = declared("1.8.0")
            .outdated_by("1.9.0")
            .expect("1.9.0 is newer than 1.8.0");

        assert_eq!(entry.current, "1.8.0", "the report has to say what is in the manifest");
        assert_eq!(entry.latest, "1.9.0");
        assert_eq!(
            entry.section, "dependencies",
            "the section is how a user finds the line to edit"
        );
        assert!(!entry.is_major, "1.8 to 1.9 is not a major bump");
    }

    #[test]
    fn a_major_bump_is_reported_as_one() {
        let entry = declared("1.8.0").outdated_by("2.0.0").expect("2.0.0 is newer");

        assert!(
            entry.is_major,
            "a major bump is withheld unless --major is passed, so it has to be marked"
        );
    }

    #[test]
    fn nothing_is_reported_when_the_declared_version_is_current_or_ahead() {
        assert!(
            declared("1.9.0").outdated_by("1.9.0").is_none(),
            "the version in the manifest is the latest, so there is nothing to report"
        );
        assert!(
            declared("1.9.0").outdated_by("1.8.0").is_none(),
            "a repository advertising an older release must not suggest a downgrade"
        );
    }

    #[test]
    fn the_release_is_preferred_over_the_latest_version() {
        let xml = "<metadata><versioning>\
                   <latest>2.0.0-SNAPSHOT</latest><release>1.9.0</release>\
                   </versioning></metadata>";

        assert_eq!(
            advertised_release(xml).as_deref(),
            Some("1.9.0"),
            "`latest` can name a snapshot, which nobody should be told to upgrade to"
        );
    }

    #[test]
    fn the_latest_version_is_used_when_no_release_is_advertised() {
        let xml = "<metadata><versioning><latest>1.9.0</latest></versioning></metadata>";

        assert_eq!(
            advertised_release(xml).as_deref(),
            Some("1.9.0"),
            "a repository that publishes only `latest` still answers the question"
        );
    }

    #[test]
    fn metadata_that_does_not_parse_advertises_nothing() {
        assert!(
            advertised_release("<metadata").is_none(),
            "a broken document is not an upgrade suggestion, and not an error either"
        );
    }

    #[test]
    fn is_major_bump_compares_only_the_first_segment() {
        assert!(is_major_bump("1.9.0", "2.0.0"), "1.x to 2.x is a major bump");
        assert!(
            !is_major_bump("1.9.0", "1.10.0"),
            "a minor bump within the same major is not"
        );
        assert!(
            !is_major_bump("1.0.0", "1.0.0"),
            "the same version is not a bump at all"
        );
    }

    #[test]
    fn is_major_bump_is_false_when_a_version_has_no_numeric_major() {
        // Maven versions are not all semver — `RELEASE` and dated versions turn
        // up — and guessing on those would hide ordinary updates behind --major.
        assert!(!is_major_bump("RELEASE", "2.0.0"));
        assert!(!is_major_bump("1.0.0", "SNAPSHOT"));
    }

    #[test]
    fn declared_deps_labels_each_section_it_came_from() {
        let manifest = manifest(
            "
[dependencies]
coroutines = \"org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.0\"

[dev-dependencies]
junit = \"junit:junit:4.13.2\"

[target.jvm.dependencies]
jvm-only = \"com.example:jvm-lib:1.0\"

[ksp]
room = \"androidx.room:room-compiler:2.6.1\"

[kapt]
dagger = \"com.google.dagger:dagger-compiler:2.51\"
",
        );

        let declared = declared_deps(&manifest);
        let mut labelled: Vec<(String, String)> = declared
            .iter()
            .map(|dep| (dep.artifact.clone(), dep.section.clone()))
            .collect();
        labelled.sort();

        assert_eq!(
            labelled,
            vec![
                ("dagger-compiler".to_string(), "kapt".to_string()),
                ("junit".to_string(), "dev-dependencies".to_string()),
                ("jvm-lib".to_string(), "target.jvm".to_string()),
                ("kotlinx-coroutines-core".to_string(), "dependencies".to_string()),
                ("room-compiler".to_string(), "ksp".to_string()),
            ],
            "every section a version can be declared in has to be reported, \
             and named, or `kargo outdated` silently skips it"
        );
    }

    #[test]
    fn declared_deps_reads_both_short_and_detailed_forms() {
        let manifest = manifest(
            "
[dependencies]
short = \"com.example:short-form:1.0.0\"
detailed = { group = \"com.example\", artifact = \"detailed-form\", version = \"2.0.0\" }
",
        );

        let mut declared: Vec<(String, String)> = declared_deps(&manifest)
            .into_iter()
            .map(|dep| (dep.artifact, dep.version))
            .collect();
        declared.sort();

        assert_eq!(
            declared,
            vec![
                ("detailed-form".to_string(), "2.0.0".to_string()),
                ("short-form".to_string(), "1.0.0".to_string()),
            ]
        );
    }

    #[test]
    fn declared_deps_skips_catalog_references() {
        // A catalog entry carries no version of its own, so there is nothing
        // here to compare against Maven Central.
        let manifest = manifest(
            "
[dependencies]
from-catalog = { catalog = \"coroutines\" }
",
        );

        assert!(
            declared_deps(&manifest).is_empty(),
            "a catalog reference has no version at this layer"
        );
    }

    #[test]
    fn declared_deps_skips_a_malformed_short_form() {
        let manifest = manifest("\n[dependencies]\nbroken = \"not-a-coordinate\"\n");

        assert!(
            declared_deps(&manifest).is_empty(),
            "an unparseable coordinate is skipped rather than failing the command"
        );
    }

    #[test]
    fn render_report_hides_major_bumps_unless_they_are_asked_for() {
        let entries = vec![entry("dependencies", false), entry("dependencies", true)];

        let without = render_report(&entries, false);
        let with = render_report(&entries, true);

        assert_eq!(without.len(), 3, "header, rule, and the one non-major row: {without:?}");
        assert_eq!(with.len(), 4, "--major adds the major row: {with:?}");
        assert!(
            with.last().is_some_and(|row| row.ends_with("(major)")),
            "a major bump is marked so it is not applied by accident: {with:?}"
        );
    }

    #[test]
    fn render_report_names_the_kotlin_version_rather_than_its_coordinate() {
        let rows = render_report(&[entry("package.kotlin", false)], false);

        let row = rows.last().expect("one entry renders one row");
        assert!(
            row.starts_with("kotlin "),
            "the Kotlin version is declared as `kotlin` in [package], so that is \
             what the report has to call it: {row}"
        );
    }

    #[test]
    fn render_report_with_no_entries_is_just_the_header() {
        assert_eq!(
            render_report(&[], true).len(),
            2,
            "the header and the rule are all there is to print"
        );
    }
}
