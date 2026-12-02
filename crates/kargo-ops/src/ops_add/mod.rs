//! Operation: add a dependency to Kargo.toml.
//!
//! The version is optional. `kargo add io.ktor:ktor-server-core-jvm` asks the
//! configured repositories which release is current, rather than sending the
//! user to read `maven-metadata.xml` in a browser — a file Kargo already
//! fetches for `kargo outdated`. [`version`] does that lookup and [`edit`]
//! writes the answer.

mod edit;
mod version;

use std::path::Path;

use kargo_core::manifest::Manifest;
use kargo_util::errors::KargoError;
use toml_edit::DocumentMut;

/// Options for `kargo add`.
pub struct AddOptions {
    /// `group:artifact` or `group:artifact:version`.
    pub spec: String,
    /// The version, when given as a flag instead of in the spec.
    pub version: Option<String>,
    /// The manifest key to file the dependency under, instead of the artifact id.
    pub rename: Option<String>,
    /// Add as a dev dependency.
    pub dev: bool,
    /// Add to a specific target section.
    pub target: Option<String>,
    /// Add to a specific flavor section.
    pub flavor: Option<String>,
}

/// What was written, so the caller can report it.
#[derive(Debug, Clone)]
pub struct Added {
    /// The manifest key the dependency was filed under.
    pub key: String,
    /// `group:artifact:version`, with the version that was settled on.
    pub coordinate: String,
    /// The table it went into, spelled the way the manifest spells it.
    pub section: String,
    /// Whether the version came from a repository rather than from the user.
    /// The status line says so, because a version nobody typed is worth seeing.
    pub discovered: bool,
}

#[derive(Debug)]
struct Requested {
    group: String,
    artifact: String,
    version: Option<String>,
}

impl Requested {
    // Giving the version twice is refused rather than resolved by precedence:
    // the two spellings disagreeing is a mistake, and picking a winner would
    // install a version the user did not mean to ask for.
    fn parse(opts: &AddOptions) -> miette::Result<Self> {
        let parts: Vec<&str> = opts.spec.split(':').collect();
        let (group, artifact, in_spec) = match parts.as_slice() {
            [group, artifact] => (*group, *artifact, None),
            [group, artifact, version] => (*group, *artifact, Some((*version).to_string())),
            _ => return Err(malformed(&opts.spec).into()),
        };

        if group.is_empty() || artifact.is_empty() || in_spec.as_deref().is_some_and(str::is_empty) {
            return Err(malformed(&opts.spec).into());
        }
        if in_spec.is_some() && opts.version.is_some() {
            return Err(KargoError::Usage {
                message: format!(
                    "`{}` already names a version, so --version has nothing to add",
                    opts.spec
                ),
                help: "Give the version once: either kargo add group:artifact:version \
                       or kargo add group:artifact --version <version>"
                    .to_string(),
            }
            .into());
        }

        Ok(Self {
            group: group.to_string(),
            artifact: artifact.to_string(),
            version: in_spec.or_else(|| opts.version.clone()),
        })
    }
}

fn malformed(spec: &str) -> KargoError {
    KargoError::Usage {
        message: format!("`{spec}` is not a dependency coordinate"),
        help: "Use group:artifact to take the current release, or group:artifact:version to pin \
               one, e.g. kargo add org.jetbrains.kotlinx:kotlinx-coroutines-core"
            .to_string(),
    }
}

/// Add a dependency to `Kargo.toml` using format-preserving edits.
///
/// Reaches the network only when the version was left out, and only after the
/// manifest has been read and parsed: an add that was going to fail on the
/// file should not spend a round trip first.
///
/// # Errors
///
/// `KargoError::Manifest` if the manifest cannot be read, parsed or written
/// back, `KargoError::Usage` if the coordinate carries a version and
/// `--version` does too, and `KargoError::Offline` if the version has to be
/// discovered under `--offline`.
pub async fn add_dependency(manifest_path: &Path, opts: &AddOptions) -> miette::Result<Added> {
    let content = std::fs::read_to_string(manifest_path).map_err(|e| KargoError::Manifest {
        message: format!("Failed to read {}: {e}", manifest_path.display()),
    })?;
    let mut doc: DocumentMut = content.parse().map_err(|e| KargoError::Manifest {
        message: format!("Failed to parse Kargo.toml: {e}"),
    })?;

    let requested = Requested::parse(opts)?;
    let discovered = requested.version.is_none();
    let version = match requested.version {
        Some(version) => version,
        None => {
            let manifest = Manifest::from_path(manifest_path)?;
            version::latest_release(&manifest, &requested.group, &requested.artifact).await?
        }
    };

    let key = opts.rename.clone().unwrap_or_else(|| requested.artifact.clone());
    let coordinate = format!("{}:{}:{version}", requested.group, requested.artifact);
    let path = section_path(opts);
    edit::insert(&mut doc, &path_refs(&path), &key, &coordinate);

    std::fs::write(manifest_path, doc.to_string()).map_err(KargoError::Io)?;

    Ok(Added {
        key,
        coordinate,
        section: section_label(&path),
        discovered,
    })
}

// `--target` wins over `--flavor` and both over `--dev`, which is the order the
// command has always applied them in.
fn section_path(opts: &AddOptions) -> Vec<String> {
    if let Some(target) = &opts.target {
        vec!["target".into(), target.clone(), "dependencies".into()]
    } else if let Some(flavor) = &opts.flavor {
        vec!["flavor".into(), flavor.clone(), "dependencies".into()]
    } else if opts.dev {
        vec!["dev-dependencies".into()]
    } else {
        vec!["dependencies".into()]
    }
}

fn path_refs(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

// `[target.jvm.dependencies]`, the way the manifest spells the heading.
fn section_label(path: &[String]) -> String {
    format!("[{}]", path.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(spec: &str) -> AddOptions {
        AddOptions {
            spec: spec.to_string(),
            version: None,
            rename: None,
            dev: false,
            target: None,
            flavor: None,
        }
    }

    #[test]
    fn a_two_part_spec_leaves_the_version_open() {
        let requested = Requested::parse(&options("io.ktor:ktor-server-core-jvm")).expect("a valid coordinate");

        assert_eq!(requested.group, "io.ktor");
        assert_eq!(requested.artifact, "ktor-server-core-jvm");
        assert!(
            requested.version.is_none(),
            "an open version is what sends this to the repositories"
        );
    }

    #[test]
    fn a_three_part_spec_pins_the_version_it_names() {
        let requested = Requested::parse(&options("com.example:lib:1.2.3")).expect("a valid coordinate");

        assert_eq!(requested.version.as_deref(), Some("1.2.3"));
    }

    #[test]
    fn the_version_flag_fills_in_a_two_part_spec() {
        let requested = Requested::parse(&AddOptions {
            version: Some("4.5.6".to_string()),
            ..options("com.example:lib")
        })
        .expect("a valid coordinate");

        assert_eq!(requested.version.as_deref(), Some("4.5.6"));
    }

    #[test]
    fn naming_the_version_twice_is_refused_rather_than_ranked() {
        let err = Requested::parse(&AddOptions {
            version: Some("4.5.6".to_string()),
            ..options("com.example:lib:1.2.3")
        })
        .expect_err("the two spellings may disagree, and picking one would install a surprise");

        let rendered = format!("{err:?}");
        assert!(
            rendered.contains("already names a version"),
            "the message has to say which half is redundant: {rendered}"
        );
    }

    #[test]
    fn a_spec_with_too_many_parts_is_refused() {
        assert!(
            Requested::parse(&options("a:b:c:d")).is_err(),
            "four parts is not a coordinate"
        );
    }

    #[test]
    fn a_bare_name_is_refused_with_both_forms_in_the_help() {
        let err = Requested::parse(&options("coroutines")).expect_err("one part is not a coordinate");

        let rendered = format!("{err:?}");
        assert!(
            rendered.contains("group:artifact") && rendered.contains("group:artifact:version"),
            "the help names both accepted forms, now that there are two: {rendered}"
        );
    }

    #[test]
    fn an_empty_segment_is_refused() {
        assert!(Requested::parse(&options(":lib:1.0")).is_err(), "no group");
        assert!(Requested::parse(&options("com.example::1.0")).is_err(), "no artifact");
        assert!(Requested::parse(&options("com.example:lib:")).is_err(), "no version");
    }

    #[test]
    fn the_section_follows_the_flags_in_order() {
        assert_eq!(section_label(&section_path(&options("g:a:1"))), "[dependencies]");
        assert_eq!(
            section_label(&section_path(&AddOptions {
                dev: true,
                ..options("g:a:1")
            })),
            "[dev-dependencies]"
        );
        assert_eq!(
            section_label(&section_path(&AddOptions {
                target: Some("jvm".into()),
                ..options("g:a:1")
            })),
            "[target.jvm.dependencies]"
        );
        assert_eq!(
            section_label(&section_path(&AddOptions {
                flavor: Some("paid".into()),
                ..options("g:a:1")
            })),
            "[flavor.paid.dependencies]"
        );
    }

    /// `--target` and `--flavor` together was already resolved in favour of
    /// the target; pinned so the precedence does not drift silently.
    #[test]
    fn target_wins_over_flavor_and_dev() {
        let path = section_path(&AddOptions {
            target: Some("jvm".into()),
            flavor: Some("paid".into()),
            dev: true,
            ..options("g:a:1")
        });

        assert_eq!(section_label(&path), "[target.jvm.dependencies]");
    }
}
