//! Operation: check for outdated direct dependencies.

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

/// Check direct dependencies for available updates and print a report.
pub async fn outdated(project_root: &Path, opts: &OutdatedOptions) -> miette::Result<()> {
    let manifest_path = project_root.join("Kargo.toml");
    let manifest = Manifest::from_path(&manifest_path)?;
    let repos = resolver::build_repos(&manifest);
    let sp = ui::spinner("Checking for outdated dependencies...");
    let client = download::build_client()?;

    let mut declared = collect_declared_deps_with_section(&manifest);

    // Include the Kotlin version from [package]
    declared.push((
        "org.jetbrains.kotlin".to_string(),
        "kotlin-stdlib".to_string(),
        manifest.package.kotlin.clone(),
        "package.kotlin".to_string(),
    ));

    let semaphore = Arc::new(Semaphore::new(8));
    let mut join_set = JoinSet::new();

    for (group, artifact, version, section) in declared {
        let repos = repos.clone();
        let client = client.clone();
        let sem = semaphore.clone();

        join_set.spawn(async move {
            let _permit = sem.acquire().await.unwrap();
            for repo in &repos {
                let url = repo.metadata_url(&group, &artifact);
                match download::download_text(&client, repo, &url).await {
                    Ok(Some(xml)) => {
                        if let Ok(meta) = metadata::parse_metadata(&xml) {
                            if let Some(ref latest) = meta.release.or(meta.latest) {
                                let current = MavenVersion::parse(&version);
                                let latest_v = MavenVersion::parse(latest);
                                if latest_v > current {
                                    let is_major = is_major_bump(&version, latest);
                                    return Ok(Some(OutdatedEntry {
                                        group,
                                        artifact,
                                        current: version,
                                        latest: latest.clone(),
                                        is_major,
                                        section,
                                    }));
                                }
                            }
                        }
                        break;
                    }
                    Ok(None) => continue,
                    Err(e) => return Err(e),
                }
            }
            Ok(None)
        });
    }

    let mut entries: Vec<OutdatedEntry> = Vec::new();
    while let Some(result) = join_set.join_next().await {
        match result {
            Ok(Ok(Some(entry))) => entries.push(entry),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(None)) => {}
            Err(e) => return Err(miette::miette!("Background task failed: {}", e)),
        }
    }

    sp.finish_and_clear();

    if entries.is_empty() {
        ui::status("Outdated", "all dependencies are up to date");
        return Ok(());
    }

    for line in render_report(&entries, opts.major) {
        ui::data(&line);
    }

    Ok(())
}

/// Render the report table, header included.
///
/// `include_major` mirrors `--major`: a major bump is listed only when it is
/// asked for, because applying one is not a routine update.
fn render_report(entries: &[OutdatedEntry], include_major: bool) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{:<50} {:<15} {:<15} Section",
            "Dependency", "Current", "Latest"
        ),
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

/// Collect direct dependencies with their section label for display.
fn collect_declared_deps_with_section(
    manifest: &Manifest,
) -> Vec<(String, String, String, String)> {
    use kargo_core::dependency::{Dependency, MavenCoordinate};

    let mut declared = Vec::new();

    let extract = |dep: &Dependency| -> Option<(String, String, String)> {
        match dep {
            Dependency::Short(s) => {
                let coord = MavenCoordinate::parse(s)?;
                Some((coord.group_id, coord.artifact_id, coord.version))
            }
            Dependency::Detailed(d) => {
                Some((d.group.clone(), d.artifact.clone(), d.version.clone()))
            }
            Dependency::Catalog(_) => None,
        }
    };

    for dep in manifest.dependencies.values() {
        if let Some((g, a, v)) = extract(dep) {
            declared.push((g, a, v, "dependencies".to_string()));
        }
    }
    for dep in manifest.dev_dependencies.values() {
        if let Some((g, a, v)) = extract(dep) {
            declared.push((g, a, v, "dev-dependencies".to_string()));
        }
    }
    for (target_name, target_deps) in &manifest.target {
        for dep in target_deps.dependencies.values() {
            if let Some((g, a, v)) = extract(dep) {
                declared.push((g, a, v, format!("target.{target_name}")));
            }
        }
    }
    for dep in manifest.ksp.values() {
        if let Some((g, a, v)) = extract(dep) {
            declared.push((g, a, v, "ksp".to_string()));
        }
    }
    for dep in manifest.kapt.values() {
        if let Some((g, a, v)) = extract(dep) {
            declared.push((g, a, v, "kapt".to_string()));
        }
    }

    declared
}

/// Quick heuristic: check if the first numeric segment differs.
fn is_major_bump(current: &str, latest: &str) -> bool {
    let c_major = current
        .split('.')
        .next()
        .and_then(|s| s.parse::<u64>().ok());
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
            latest: if is_major {
                "2.0.0".into()
            } else {
                "1.1.0".into()
            },
            is_major,
            section: section.into(),
        }
    }

    // -- is_major_bump -----------------------------------------------------

    #[test]
    fn is_major_bump_compares_only_the_first_segment() {
        assert!(
            is_major_bump("1.9.0", "2.0.0"),
            "1.x to 2.x is a major bump"
        );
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

    // -- collect_declared_deps_with_section --------------------------------

    #[test]
    fn collect_declared_deps_labels_each_section_it_came_from() {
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

        let declared = collect_declared_deps_with_section(&manifest);
        let mut labelled: Vec<(String, String)> = declared
            .iter()
            .map(|(_, artifact, _, section)| (artifact.clone(), section.clone()))
            .collect();
        labelled.sort();

        assert_eq!(
            labelled,
            vec![
                ("dagger-compiler".to_string(), "kapt".to_string()),
                ("junit".to_string(), "dev-dependencies".to_string()),
                ("jvm-lib".to_string(), "target.jvm".to_string()),
                (
                    "kotlinx-coroutines-core".to_string(),
                    "dependencies".to_string()
                ),
                ("room-compiler".to_string(), "ksp".to_string()),
            ],
            "every section a version can be declared in has to be reported, \
             and named, or `kargo outdated` silently skips it"
        );
    }

    #[test]
    fn collect_declared_deps_reads_both_short_and_detailed_forms() {
        let manifest = manifest(
            "
[dependencies]
short = \"com.example:short-form:1.0.0\"
detailed = { group = \"com.example\", artifact = \"detailed-form\", version = \"2.0.0\" }
",
        );

        let mut declared: Vec<(String, String)> = collect_declared_deps_with_section(&manifest)
            .into_iter()
            .map(|(_, artifact, version, _)| (artifact, version))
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
    fn collect_declared_deps_skips_catalog_references() {
        // A catalog entry carries no version of its own, so there is nothing
        // here to compare against Maven Central.
        let manifest = manifest(
            "
[dependencies]
from-catalog = { catalog = \"coroutines\" }
",
        );

        assert!(
            collect_declared_deps_with_section(&manifest).is_empty(),
            "a catalog reference has no version at this layer"
        );
    }

    #[test]
    fn collect_declared_deps_skips_a_malformed_short_form() {
        let manifest = manifest("\n[dependencies]\nbroken = \"not-a-coordinate\"\n");

        assert!(
            collect_declared_deps_with_section(&manifest).is_empty(),
            "an unparseable coordinate is skipped rather than failing the command"
        );
    }

    // -- render_report -----------------------------------------------------

    #[test]
    fn render_report_hides_major_bumps_unless_they_are_asked_for() {
        let entries = vec![entry("dependencies", false), entry("dependencies", true)];

        let without = render_report(&entries, false);
        let with = render_report(&entries, true);

        assert_eq!(
            without.len(),
            3,
            "header, rule, and the one non-major row: {without:?}"
        );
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
