//! Maven coordinate parsing and the default dependency scope.

use kargo_core::dependency::{self, MavenCoordinate};

#[test]
fn maven_coordinate_parse_valid() {
    let coord = MavenCoordinate::parse("com.example:my-lib:1.0.0").unwrap();
    assert_eq!(coord.group_id, "com.example");
    assert_eq!(coord.artifact_id, "my-lib");
    assert_eq!(coord.version, "1.0.0");
}

#[test]
fn maven_coordinate_parse_two_parts_returns_none() {
    assert!(MavenCoordinate::parse("group:artifact").is_none());
}

#[test]
fn maven_coordinate_parse_empty_string() {
    assert!(MavenCoordinate::parse("").is_none());
}

#[test]
fn maven_coordinate_parse_four_parts_returns_none() {
    assert!(MavenCoordinate::parse("group:artifact:version:extra").is_none());
}

#[test]
fn maven_coordinate_display_roundtrip() {
    let s = "com.example:my-lib:1.0.0";
    let coord = MavenCoordinate::parse(s).unwrap();
    assert_eq!(coord.to_string(), s);
}

#[test]
fn dependency_scope_default_is_compile() {
    assert_eq!(dependency::Scope::default(), dependency::Scope::Compile);
}

/// The whole point of the reduction: a packaging that is a jar under another
/// name must not become a file extension. Guava declares `bundle`, and asking
/// Central for `guava-33.0.0-jre.bundle` gets a 404 -- which locked it with no
/// checksum and put it on no classpath.
#[test]
fn a_packaging_that_is_really_a_jar_resolves_to_jar() {
    for declared in ["jar", "bundle", "maven-plugin", "ejb", "eclipse-plugin", "pom", ""] {
        assert_eq!(
            dependency::artifact_packaging(declared),
            "jar",
            "`{declared}` names a jar, so that is the file to fetch"
        );
    }
}

#[test]
fn an_android_library_keeps_its_own_packaging() {
    assert_eq!(
        dependency::artifact_packaging("aar"),
        "aar",
        "the one packaging Kargo fetches and unpacks differently"
    );
}
