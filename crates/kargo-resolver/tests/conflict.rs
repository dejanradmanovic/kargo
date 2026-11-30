//! Conflict report rendering, empty and populated.

use kargo_resolver::conflict::{ConflictReport, VersionConflict};

#[test]
fn empty_report() {
    let report = ConflictReport::new();
    assert!(report.is_empty());
    assert_eq!(report.len(), 0);
    assert_eq!(report.to_string(), "No version conflicts.");
}

#[test]
fn report_with_conflicts() {
    let mut report = ConflictReport::new();
    report.add(VersionConflict {
        group: "org.example".to_string(),
        artifact: "lib".to_string(),
        requested: "2.0".to_string(),
        resolved: "1.0".to_string(),
        reason: "nearest wins (depth 1 vs 2)".to_string(),
    });
    assert!(!report.is_empty());
    assert_eq!(report.len(), 1);
    let s = report.to_string();
    assert!(s.contains("org.example:lib"));
    assert!(s.contains("requested 2.0 but resolved 1.0"));
}
