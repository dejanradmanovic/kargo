//! `maven-metadata.xml` parsing, for release and SNAPSHOT metadata alike.

use kargo_maven::metadata::{parse_metadata, parse_snapshot_metadata, SnapshotMetadata};

#[test]
fn parse_artifact_metadata() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<metadata>
  <groupId>org.jetbrains.kotlinx</groupId>
  <artifactId>kotlinx-coroutines-core</artifactId>
  <versioning>
    <latest>1.8.0</latest>
    <release>1.8.0</release>
    <versions>
      <version>1.6.0</version>
      <version>1.7.0</version>
      <version>1.7.3</version>
      <version>1.8.0</version>
    </versions>
    <lastUpdated>20240101120000</lastUpdated>
  </versioning>
</metadata>"#;
    let meta = parse_metadata(xml).unwrap();
    assert_eq!(meta.group_id.as_deref(), Some("org.jetbrains.kotlinx"));
    assert_eq!(meta.artifact_id.as_deref(), Some("kotlinx-coroutines-core"));
    assert_eq!(meta.latest.as_deref(), Some("1.8.0"));
    assert_eq!(meta.release.as_deref(), Some("1.8.0"));
    assert_eq!(meta.versions.len(), 4);
    assert_eq!(meta.versions[0], "1.6.0");
    assert_eq!(meta.versions[3], "1.8.0");
}

#[test]
fn parse_snapshot_meta() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<metadata>
  <groupId>com.example</groupId>
  <artifactId>my-lib</artifactId>
  <version>1.0-SNAPSHOT</version>
  <versioning>
    <snapshot>
      <timestamp>20240615.143022</timestamp>
      <buildNumber>42</buildNumber>
    </snapshot>
    <lastUpdated>20240615143022</lastUpdated>
  </versioning>
</metadata>"#;
    let meta = parse_snapshot_metadata(xml).unwrap();
    assert_eq!(meta.timestamp.as_deref(), Some("20240615.143022"));
    assert_eq!(meta.build_number, Some(42));

    let base = meta.snapshot_base("my-lib").unwrap();
    assert_eq!(base, "my-lib-1.0-20240615.143022-42");
}

#[test]
fn snapshot_base_returns_none_for_non_snapshot() {
    let meta = SnapshotMetadata {
        version: Some("1.0.0".to_string()),
        timestamp: Some("20240101.000000".to_string()),
        build_number: Some(1),
        ..Default::default()
    };
    assert!(meta.snapshot_base("lib").is_none());
}
