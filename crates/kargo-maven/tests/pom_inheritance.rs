//! POM parent inheritance and property interpolation.
//!
//! Both are documented requirements for this crate: a POM that inherits its
//! version, its dependency management or its license from a parent is the
//! normal case in the Maven ecosystem, and getting one wrong resolves the
//! wrong artifact or reports the wrong license.

use std::collections::BTreeMap;

use kargo_maven::pom::{self, ParentRef, Pom};

fn pom(group: Option<&str>, artifact: &str, version: Option<&str>) -> Pom {
    Pom {
        group_id: group.map(str::to_string),
        artifact_id: Some(artifact.to_string()),
        version: version.map(str::to_string),
        ..Pom::default()
    }
}

fn dep(group: &str, artifact: &str, version: Option<&str>) -> pom::Dependency {
    pom::Dependency {
        group_id: group.to_string(),
        artifact_id: artifact.to_string(),
        version: version.map(str::to_string),
        scope: None,
        optional: false,
        classifier: None,
        type_: None,
        exclusions: vec![],
    }
}

fn license(name: &str) -> pom::License {
    pom::License {
        name: Some(name.to_string()),
        url: None,
    }
}

fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn a_child_inherits_the_group_and_version_it_does_not_declare() {
    let parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    let mut child = pom(None, "child", None);

    child.apply_parent(&parent);

    assert_eq!(
        child.group_id.as_deref(),
        Some("com.example"),
        "a POM with no groupId takes its parent's"
    );
    assert_eq!(
        child.version.as_deref(),
        Some("2.0.0"),
        "a POM with no version takes its parent's"
    );
}

#[test]
fn a_child_keeps_the_group_and_version_it_declares() {
    let parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    let mut child = pom(Some("com.example.sub"), "child", Some("1.0.0"));

    child.apply_parent(&parent);

    assert_eq!(child.group_id.as_deref(), Some("com.example.sub"));
    assert_eq!(
        child.version.as_deref(),
        Some("1.0.0"),
        "inheritance fills gaps; it never overwrites"
    );
}

#[test]
fn parent_properties_are_inherited_but_the_child_wins_a_conflict() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.properties = props(&[("kotlin.version", "2.2.0"), ("junit.version", "5.10.0")]);

    let mut child = pom(None, "child", None);
    child.properties = props(&[("kotlin.version", "2.3.0")]);

    child.apply_parent(&parent);

    assert_eq!(
        child.properties.get("kotlin.version").map(String::as_str),
        Some("2.3.0"),
        "the child's own property overrides the parent's"
    );
    assert_eq!(
        child.properties.get("junit.version").map(String::as_str),
        Some("5.10.0"),
        "a property the child does not set is inherited"
    );
}

#[test]
fn parent_dependency_management_is_inherited() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.dependency_management = vec![dep("junit", "junit", Some("4.13.2"))];

    let mut child = pom(None, "child", None);
    child.apply_parent(&parent);

    assert_eq!(
        child.managed_version("junit", "junit"),
        Some("4.13.2"),
        "a managed version is what pins a dependency declared without one"
    );
}

#[test]
fn a_child_managed_version_dominates_the_parent_entry() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.dependency_management = vec![dep("junit", "junit", Some("4.13.2"))];

    let mut child = pom(None, "child", None);
    child.dependency_management = vec![dep("junit", "junit", Some("5.10.0"))];

    child.apply_parent(&parent);

    assert_eq!(
        child.managed_version("junit", "junit"),
        Some("5.10.0"),
        "the nearer declaration wins, as it does in Maven"
    );
    assert_eq!(
        child.dependency_management.len(),
        1,
        "the parent entry is not appended alongside, or managed_version becomes \
         order-dependent: {:?}",
        child.dependency_management
    );
}

#[test]
fn managed_entries_for_different_artifacts_both_survive() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.dependency_management = vec![
        dep("junit", "junit", Some("4.13.2")),
        dep("org.mockito", "mockito-core", Some("5.0.0")),
    ];

    let mut child = pom(None, "child", None);
    child.dependency_management = vec![dep("junit", "junit", Some("5.10.0"))];

    child.apply_parent(&parent);

    assert_eq!(child.managed_version("junit", "junit"), Some("5.10.0"));
    assert_eq!(child.managed_version("org.mockito", "mockito-core"), Some("5.0.0"));
}

#[test]
fn applying_an_empty_parent_changes_nothing() {
    let mut child = pom(Some("com.example"), "child", Some("1.0.0"));
    child.properties = props(&[("a", "1")]);

    child.apply_parent(&Pom::default());

    assert_eq!(child.group_id.as_deref(), Some("com.example"));
    assert_eq!(child.version.as_deref(), Some("1.0.0"));
    assert_eq!(child.properties.len(), 1);
    assert!(child.dependency_management.is_empty());
}

#[test]
fn an_inherited_property_is_usable_by_interpolation() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.properties = props(&[("junit.version", "5.10.0")]);

    let mut child = pom(None, "child", None);
    child.dependencies = vec![dep("org.junit", "junit-api", Some("${junit.version}"))];

    child.apply_parent(&parent);
    child.resolve_properties();

    assert_eq!(
        child.dependencies[0].version.as_deref(),
        Some("5.10.0"),
        "inheriting a property is only useful if interpolation then sees it"
    );
}

#[test]
fn the_project_coordinates_are_available_as_properties() {
    let mut p = pom(Some("com.example"), "demo", Some("1.2.3"));
    p.packaging = Some("jar".to_string());

    assert_eq!(p.interpolate("${project.groupId}"), "com.example");
    assert_eq!(p.interpolate("${project.artifactId}"), "demo");
    assert_eq!(p.interpolate("${project.version}"), "1.2.3");
    assert_eq!(p.interpolate("${project.packaging}"), "jar");
}

#[test]
fn the_pom_prefix_is_accepted_as_an_alias() {
    let p = pom(Some("com.example"), "demo", Some("1.2.3"));

    assert_eq!(
        p.interpolate("${pom.version}"),
        "1.2.3",
        "older POMs in the wild still use the pom. prefix"
    );
    assert_eq!(p.interpolate("${pom.groupId}"), "com.example");
    assert_eq!(p.interpolate("${pom.artifactId}"), "demo");
}

#[test]
fn the_parent_coordinates_are_available_as_properties() {
    let mut p = pom(None, "child", None);
    p.parent = Some(ParentRef {
        group_id: "com.example".to_string(),
        artifact_id: "parent".to_string(),
        version: "2.0.0".to_string(),
        relative_path: None,
    });

    assert_eq!(p.interpolate("${project.parent.groupId}"), "com.example");
    assert_eq!(p.interpolate("${project.parent.version}"), "2.0.0");
}

#[test]
fn a_group_and_version_fall_back_to_the_parent_ref() {
    let mut p = pom(None, "child", None);
    p.parent = Some(ParentRef {
        group_id: "com.example".to_string(),
        artifact_id: "parent".to_string(),
        version: "2.0.0".to_string(),
        relative_path: None,
    });

    assert_eq!(
        p.interpolate("${project.version}"),
        "2.0.0",
        "a child POM usually omits its version and means the parent's"
    );
    assert_eq!(p.interpolate("${project.groupId}"), "com.example");
}

#[test]
fn a_reference_inside_surrounding_text_is_substituted_in_place() {
    let mut p = pom(Some("com.example"), "demo", Some("1.2.3"));
    p.properties = props(&[("suffix", "RELEASE")]);

    assert_eq!(
        p.interpolate("v${project.version}-${suffix}-final"),
        "v1.2.3-RELEASE-final"
    );
}

#[test]
fn a_property_that_points_at_another_property_is_followed() {
    let mut p = pom(Some("com.example"), "demo", Some("1.2.3"));
    p.properties = props(&[("outer", "${inner}"), ("inner", "resolved")]);

    assert_eq!(
        p.interpolate("${outer}"),
        "resolved",
        "chained properties are common in parent POMs"
    );
}

#[test]
fn an_unknown_property_is_left_as_written() {
    let p = pom(Some("com.example"), "demo", Some("1.2.3"));

    assert_eq!(
        p.interpolate("${no.such.property}"),
        "${no.such.property}",
        "leaving the reference visible is what makes the cause findable; \
         substituting an empty string would resolve a bogus coordinate"
    );
}

#[test]
fn a_property_cycle_terminates_instead_of_hanging() {
    let mut p = pom(Some("com.example"), "demo", Some("1.2.3"));
    p.properties = props(&[("a", "${b}"), ("b", "${a}")]);

    // The guard is an iteration cap, so the assertion is simply that this
    // returns at all; what it returns is unresolved either way.
    let out = p.interpolate("${a}");

    assert!(
        out.contains("${"),
        "a cycle cannot resolve, so the reference stays: {out}"
    );
}

#[test]
fn a_string_with_no_references_is_returned_unchanged() {
    let p = pom(Some("com.example"), "demo", Some("1.2.3"));

    assert_eq!(p.interpolate("plain-text"), "plain-text");
    assert_eq!(p.interpolate(""), "");
}

#[test]
fn an_unterminated_reference_is_left_alone() {
    let p = pom(Some("com.example"), "demo", Some("1.2.3"));

    assert_eq!(
        p.interpolate("${project.version"),
        "${project.version",
        "a malformed reference must not consume the rest of the string"
    );
}

#[test]
fn resolve_properties_covers_dependency_management_too() {
    let mut p = pom(Some("com.example"), "demo", Some("1.2.3"));
    p.properties = props(&[("junit.version", "5.10.0")]);
    p.dependency_management = vec![dep("org.junit", "junit-api", Some("${junit.version}"))];
    p.dependencies = vec![dep("${project.groupId}", "sibling", Some("${project.version}"))];

    p.resolve_properties();

    assert_eq!(
        p.managed_version("org.junit", "junit-api"),
        Some("5.10.0"),
        "a managed version is frequently written as a property reference"
    );
    assert_eq!(p.dependencies[0].group_id, "com.example");
    assert_eq!(p.dependencies[0].version.as_deref(), Some("1.2.3"));
}

#[test]
fn a_child_that_declares_no_license_inherits_its_parents() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.licenses = vec![license("Apache-2.0")];

    let mut child = pom(None, "child", None);
    child.apply_parent(&parent);

    assert_eq!(
        child
            .licenses
            .iter()
            .filter_map(|l| l.name.as_deref())
            .collect::<Vec<_>>(),
        ["Apache-2.0"],
        "a module POM declares no license of its own; the project declares it \
         once, at the top of the chain"
    );
}

#[test]
fn a_child_that_declares_a_license_keeps_only_its_own() {
    let mut parent = pom(Some("com.example"), "parent", Some("2.0.0"));
    parent.licenses = vec![license("Apache-2.0")];

    let mut child = pom(None, "child", None);
    child.licenses = vec![license("MIT")];
    child.apply_parent(&parent);

    assert_eq!(
        child
            .licenses
            .iter()
            .filter_map(|l| l.name.as_deref())
            .collect::<Vec<_>>(),
        ["MIT"],
        "the parent's license is not appended alongside: a relicensed module \
         would otherwise read as covered by both"
    );
}

#[test]
fn a_parent_with_no_license_leaves_the_child_undeclared() {
    let mut child = pom(None, "child", None);
    child.apply_parent(&pom(Some("com.example"), "parent", Some("2.0.0")));

    assert!(
        child.licenses.is_empty(),
        "nothing in the chain declared one, and inventing a line here would \
         read as an answer"
    );
}
