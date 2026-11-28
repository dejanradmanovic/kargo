use kargo_resolver::version::{MavenVersion, VersionRange};

#[test]
fn basic_ordering() {
    let v1 = MavenVersion::parse("1.0");
    let v2 = MavenVersion::parse("2.0");
    assert!(v1 < v2);
}

#[test]
fn three_part_ordering() {
    let v1 = MavenVersion::parse("1.0.0");
    let v2 = MavenVersion::parse("1.0.1");
    let v3 = MavenVersion::parse("1.1.0");
    assert!(v1 < v2);
    assert!(v2 < v3);
}

#[test]
fn qualifier_ordering() {
    let alpha = MavenVersion::parse("1.0-alpha");
    let beta = MavenVersion::parse("1.0-beta");
    let rc = MavenVersion::parse("1.0-rc");
    let release = MavenVersion::parse("1.0");
    let sp = MavenVersion::parse("1.0-sp");

    assert!(alpha < beta);
    assert!(beta < rc);
    assert!(rc < release);
    assert!(release < sp);
}

#[test]
fn snapshot_before_release() {
    let snap = MavenVersion::parse("1.0-SNAPSHOT");
    let rel = MavenVersion::parse("1.0");
    assert!(snap < rel);
}

#[test]
fn trailing_zeros_equal() {
    let v1 = MavenVersion::parse("1.0");
    let v2 = MavenVersion::parse("1.0.0");
    assert_eq!(v1, v2);
}

#[test]
fn numeric_vs_string() {
    let v1 = MavenVersion::parse("1.0.0");
    let v2 = MavenVersion::parse("1.0.0-jre");
    // Numeric 0 > text qualifier
    assert!(v1 > v2);
}

#[test]
fn guava_style_versions() {
    let v1 = MavenVersion::parse("31.0-jre");
    let v2 = MavenVersion::parse("32.0-jre");
    assert!(v1 < v2);
}

#[test]
fn is_snapshot() {
    let v = MavenVersion::parse("1.0-SNAPSHOT");
    assert!(v.is_snapshot());
    assert_eq!(v.base_version(), "1.0");

    let v2 = MavenVersion::parse("1.0.0");
    assert!(!v2.is_snapshot());
}

#[test]
fn version_range_inclusive() {
    let range = VersionRange::parse("[1.0,2.0]").unwrap();
    assert!(range.contains(&MavenVersion::parse("1.0")));
    assert!(range.contains(&MavenVersion::parse("1.5")));
    assert!(range.contains(&MavenVersion::parse("2.0")));
    assert!(!range.contains(&MavenVersion::parse("0.9")));
    assert!(!range.contains(&MavenVersion::parse("2.1")));
}

#[test]
fn version_range_exclusive_upper() {
    let range = VersionRange::parse("[1.0,2.0)").unwrap();
    assert!(range.contains(&MavenVersion::parse("1.0")));
    assert!(range.contains(&MavenVersion::parse("1.9.9")));
    assert!(!range.contains(&MavenVersion::parse("2.0")));
}

#[test]
fn version_range_open_lower() {
    let range = VersionRange::parse("(,2.0)").unwrap();
    assert!(range.contains(&MavenVersion::parse("1.0")));
    assert!(!range.contains(&MavenVersion::parse("2.0")));
}

#[test]
fn version_range_exact() {
    let range = VersionRange::parse("[1.5]").unwrap();
    assert!(range.contains(&MavenVersion::parse("1.5")));
    assert!(!range.contains(&MavenVersion::parse("1.4")));
    assert!(!range.contains(&MavenVersion::parse("1.6")));
}

#[test]
fn bare_version_not_a_range() {
    assert!(VersionRange::parse("1.0").is_none());
}

#[test]
fn display() {
    let v = MavenVersion::parse("1.8.0");
    assert_eq!(v.to_string(), "1.8.0");
}
