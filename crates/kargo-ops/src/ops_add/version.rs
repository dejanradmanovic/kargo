//! Which version to add when the coordinate does not name one.

use kargo_core::manifest::Manifest;
use kargo_maven::repository::Repository;
use kargo_maven::{download, metadata};
use kargo_resolver::resolver;
use kargo_util::errors::KargoError;
use kargo_util::net;

/// The current release of `group:artifact`, from the first repository that
/// lists it.
///
/// The first answer wins rather than the highest across all of them: a
/// dependency resolves from one repository, so a later one's metadata
/// describes a different artifact that happens to share a coordinate. This is
/// the same rule `ops_outdated::newer_release` follows.
pub(super) async fn latest_release(manifest: &Manifest, group: &str, artifact: &str) -> miette::Result<String> {
    let repos = resolver::build_repos(manifest);

    if net::offline() {
        return Err(KargoError::Usage {
            message: format!("--offline cannot discover the current version of {group}:{artifact}"),
            help: format!(
                "Name the version yourself: kargo add {group}:{artifact}:<version>\n\
                 The cache holds artifacts, not the list of what has been published since."
            ),
        }
        .into());
    }

    let client = download::build_client()?;
    for repo in &repos {
        let url = repo.metadata_url(group, artifact);
        let Some(xml) = download::text(&client, repo, &url).await? else {
            continue;
        };
        if let Some(version) = advertised_release(&xml) {
            return Ok(version);
        }
    }

    Err(KargoError::Usage {
        message: format!("No versions found for {group}:{artifact} in any configured repository"),
        help: format!(
            "Checked {}.\n\
             A `-jvm` or `-core` suffix is easy to miss, so check the artifact id first; \
             otherwise add the repository that serves it to [repositories].",
            named(&repos)
        ),
    }
    .into())
}

/// The release a metadata document advertises, never a snapshot.
///
/// `<release>` rather than `<latest>`: `latest` can name a staged snapshot,
/// and a version written into a manifest has to be one a plain `kargo build`
/// will resolve. A repository that omits `<release>` falls back to the newest
/// non-snapshot entry in `<versions>` for the same reason -- falling back to
/// `<latest>`, as `ops_outdated` does when merely *reporting* an upgrade,
/// would write the snapshot this is avoiding.
fn advertised_release(xml: &str) -> Option<String> {
    let meta = metadata::parse(xml).ok()?;
    if let Some(release) = meta.release.filter(|v| !is_snapshot(v)) {
        return Some(release);
    }

    // `<versions>` is oldest first, so the last non-snapshot is the newest.
    meta.versions.into_iter().rfind(|v| !is_snapshot(v))
}

fn is_snapshot(version: &str) -> bool {
    version.ends_with("-SNAPSHOT")
}

/// The repositories that were asked, for an error that has to let the reader
/// tell a typo from a repository they forgot to configure.
fn named(repos: &[Repository]) -> String {
    if repos.is_empty() {
        return "no repositories".to_string();
    }
    repos.iter().map(|r| r.url.as_str()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata_xml(body: &str) -> String {
        format!("<metadata><versioning>{body}</versioning></metadata>")
    }

    #[test]
    fn the_release_is_preferred_over_the_latest() {
        let xml = metadata_xml("<latest>2.0.0-SNAPSHOT</latest><release>1.9.0</release>");

        assert_eq!(
            advertised_release(&xml).as_deref(),
            Some("1.9.0"),
            "a staged snapshot must never be written into a manifest"
        );
    }

    /// Not every repository writes `<release>`. Falling back to `<latest>`
    /// would reintroduce the snapshot this is avoiding, so the newest
    /// non-snapshot version is used instead.
    #[test]
    fn a_missing_release_falls_back_to_the_newest_listed_non_snapshot() {
        let xml = metadata_xml(
            "<latest>2.0.0-SNAPSHOT</latest>\
             <versions><version>1.0.0</version><version>1.5.0</version>\
             <version>2.0.0-SNAPSHOT</version></versions>",
        );

        assert_eq!(
            advertised_release(&xml).as_deref(),
            Some("1.5.0"),
            "the newest version that is not a snapshot"
        );
    }

    #[test]
    fn a_release_that_is_itself_a_snapshot_is_not_taken() {
        let xml = metadata_xml(
            "<release>3.0.0-SNAPSHOT</release>\
             <versions><version>2.1.0</version><version>3.0.0-SNAPSHOT</version></versions>",
        );

        assert_eq!(
            advertised_release(&xml).as_deref(),
            Some("2.1.0"),
            "a repository can advertise a snapshot as its release; it is still a snapshot"
        );
    }

    #[test]
    fn metadata_listing_only_snapshots_advertises_nothing() {
        let xml = metadata_xml("<versions><version>1.0.0-SNAPSHOT</version></versions>");

        assert!(
            advertised_release(&xml).is_none(),
            "better to say nothing was found than to write a snapshot"
        );
    }

    #[test]
    fn metadata_that_does_not_parse_advertises_nothing() {
        assert!(advertised_release("<metadata").is_none(), "a truncated document");
    }

    fn repo(name: &str, url: &str) -> Repository {
        Repository {
            name: name.to_string(),
            url: url.to_string(),
            username: None,
            password: None,
        }
    }

    #[test]
    fn the_error_names_every_repository_it_asked() {
        let repos = vec![
            repo("central", "https://repo.maven.apache.org/maven2"),
            repo("internal", "https://nexus.example.com/releases"),
        ];

        let named = named(&repos);

        assert!(
            named.contains("repo.maven.apache.org") && named.contains("nexus.example.com"),
            "the reader has to be able to tell a typo from a missing repository: {named}"
        );
    }

    #[test]
    fn no_repositories_is_said_rather_than_left_blank() {
        assert_eq!(named(&[]), "no repositories");
    }
}
