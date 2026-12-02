//! Dependency declarations and Maven coordinates, in the short, detailed and catalog forms a
//! manifest may use.

use serde::{Deserialize, Serialize};

/// The `<packaging>` a POM that declares none is taken to mean.
///
/// Maven's own default, which is why every reader may treat the field as
/// present.
pub const JAR_PACKAGING: &str = "jar";

/// The `<packaging>` an Android library declares.
///
/// The archive holds a `classes.jar` plus the resources, manifest and
/// consumer rules a jar has nowhere to put, so it is fetched and unpacked
/// rather than put on a classpath as it arrives.
pub const AAR_PACKAGING: &str = "aar";

/// The packaging a coordinate's file is actually published under, which is
/// not always the `<packaging>` its POM declares.
///
/// Most packagings are a jar with a label on it. `bundle` is the
/// maven-bundle-plugin's OSGi packaging and Guava declares it;
/// `maven-plugin`, `ejb` and `eclipse-plugin` are jars too. Taking the
/// declared word as the file extension asks a repository for
/// `guava-33.0.0-jre.bundle`, which no repository has — so such an artifact
/// locks with no checksum and reaches no classpath.
///
/// Only a packaging Kargo can actually do something with is kept, which today
/// is [`AAR_PACKAGING`]. Everything else resolves to [`JAR_PACKAGING`], which
/// is what every one of them was fetched as before packaging was read at all.
pub fn artifact_packaging(declared: &str) -> &'static str {
    match declared {
        AAR_PACKAGING => AAR_PACKAGING,
        _ => JAR_PACKAGING,
    }
}

/// A dependency specification in Kargo.toml.
///
/// Supports both shorthand (`"group:artifact:version"`) and detailed forms.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    /// `"group:artifact:version"`, the form most declarations use.
    Short(String),
    /// A table, for anything the short form cannot say: a scope, an
    /// exclusion, a classifier.
    Detailed(Detailed),
    /// `{ catalog = "name" }`, which takes its version from `[catalog]`.
    Catalog(Catalog),
}

/// A dependency with explicit group, artifact, version, and optional metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detailed {
    /// Maven group id.
    pub group: String,
    /// Maven artifact id.
    pub artifact: String,
    /// The version asked for. Resolution may settle on another when two
    /// declarations disagree.
    pub version: String,
    /// When the dependency is needed. Absent means `compile`.
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Declared optional, so consumers of this project do not inherit it.
    #[serde(default)]
    pub optional: bool,
    /// Transitive dependencies to leave out of the graph.
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
    /// A Maven classifier, which selects a variant of the same artifact such
    /// as `sources` or a platform-specific build.
    #[serde(default)]
    pub classifier: Option<String>,
}

/// A reference to a version catalog entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    /// The name of the `[catalog]` entry to use.
    pub catalog: String,
    /// Whether the name refers to a bundle rather than a single library, in
    /// which case every library in it is declared.
    #[serde(default)]
    pub bundle: bool,
}

/// A transitive dependency to exclude.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Exclusion {
    /// The group to exclude from.
    pub group: String,
    /// The artifact to exclude. Absent excludes the whole group.
    #[serde(default)]
    pub artifact: Option<String>,
}

/// Maven-compatible dependency scope.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Needed to compile and to run. The default.
    #[default]
    Compile,
    /// Needed to run, but not to compile against.
    Runtime,
    /// Needed to compile, but supplied by the environment at run time.
    Provided,
    /// Needed only by the tests.
    Test,
}

/// Maven coordinates parsed from a shorthand string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MavenCoordinate {
    /// Maven group id, e.g. `org.jetbrains.kotlin`.
    pub group_id: String,
    /// Maven artifact id, e.g. `kotlin-stdlib`.
    pub artifact_id: String,
    /// The exact version, as the string named it.
    pub version: String,
}

impl MavenCoordinate {
    /// Parse `"group:artifact:version"` into coordinates.
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() == 3 {
            Some(Self {
                group_id: parts[0].to_string(),
                artifact_id: parts[1].to_string(),
                version: parts[2].to_string(),
            })
        } else {
            None
        }
    }
}

impl std::fmt::Display for MavenCoordinate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.group_id, self.artifact_id, self.version)
    }
}
