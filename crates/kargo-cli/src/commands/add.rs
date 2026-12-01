//! Handler for `kargo add`.

use miette::Result;

use kargo_ops::ops_add::{self, AddOptions, Added};
use kargo_ops::ops_fetch::FetchOptions;

use crate::cli::AddArgs;

pub async fn exec(args: &AddArgs) -> Result<()> {
    let project_root = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;
    let manifest_path = project_root.join("Kargo.toml");

    if !manifest_path.is_file() {
        return Err(kargo_util::errors::KargoError::Manifest {
            message: "No Kargo.toml found in current directory".to_string(),
        }
        .into());
    }

    let added = ops_add::add_dependency(
        &manifest_path,
        &AddOptions {
            spec: args.dep.clone(),
            version: args.version.clone(),
            rename: args.rename.clone(),
            dev: args.dev,
            target: args.target.clone(),
            flavor: args.flavor.clone(),
        },
    )
    .await?;

    kargo_util::ui::status("Added", &status_line(&added));

    kargo_ops::ops_fetch::fetch(&project_root, &FetchOptions::default()).await?;

    Ok(())
}

/// What the `Added` line says.
///
/// A version the user did not type is called out as the latest, because it is
/// the one fact about the edit they cannot predict -- and it is now in their
/// manifest and their lockfile.
fn status_line(added: &Added) -> String {
    let coordinate = if added.discovered {
        format!("{} (latest)", added.coordinate)
    } else {
        added.coordinate.clone()
    };

    if added.key == artifact_of(&added.coordinate) {
        format!("{coordinate} to {}", added.section)
    } else {
        format!("{coordinate} as `{}` to {}", added.key, added.section)
    }
}

/// The artifact id out of a `group:artifact:version` string.
fn artifact_of(coordinate: &str) -> &str {
    coordinate.split(':').nth(1).unwrap_or(coordinate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(key: &str, discovered: bool) -> Added {
        Added {
            key: key.to_string(),
            coordinate: "io.ktor:ktor-server-core-jvm:3.6.2".to_string(),
            section: "[dependencies]".to_string(),
            discovered,
        }
    }

    #[test]
    fn a_version_the_user_typed_is_reported_plainly() {
        assert_eq!(
            status_line(&added("ktor-server-core-jvm", false)),
            "io.ktor:ktor-server-core-jvm:3.6.2 to [dependencies]"
        );
    }

    #[test]
    fn a_discovered_version_is_marked_as_the_latest() {
        let line = status_line(&added("ktor-server-core-jvm", true));

        assert_eq!(
            line, "io.ktor:ktor-server-core-jvm:3.6.2 (latest) to [dependencies]",
            "the version is the one thing about this edit the user could not predict"
        );
    }

    #[test]
    fn a_renamed_key_is_named_so_the_manifest_is_still_searchable() {
        let line = status_line(&added("ktor-server", false));

        assert_eq!(
            line, "io.ktor:ktor-server-core-jvm:3.6.2 as `ktor-server` to [dependencies]",
            "grepping for the artifact id would not find the key it was filed under"
        );
    }

    #[test]
    fn the_artifact_id_is_the_middle_segment() {
        assert_eq!(
            artifact_of("io.ktor:ktor-server-core-jvm:3.6.2"),
            "ktor-server-core-jvm"
        );
        assert_eq!(
            artifact_of("nonsense"),
            "nonsense",
            "a malformed coordinate is returned whole"
        );
    }
}
