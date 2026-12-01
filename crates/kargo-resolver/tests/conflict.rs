//! Conflict report rendering, empty and populated.

use kargo_resolver::conflict::{Conflict, Report};

#[test]
fn empty_report() {
    let report = Report::new();
    assert!(report.is_empty());
    assert_eq!(report.len(), 0);
    assert_eq!(report.to_string(), "No version conflicts.");
}

#[test]
fn report_with_conflicts() {
    let mut report = Report::new();
    report.add(Conflict {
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

/// kargo#182: the same disagreement reached from a dozen POMs is one entry.
/// Before `--conflicts` reported anything, the repetition was invisible.
#[test]
fn the_same_conflict_is_recorded_once() {
    let mut report = Report::new();
    let twice = Conflict {
        group: "org.jetbrains.kotlin".to_string(),
        artifact: "kotlin-stdlib".to_string(),
        requested: "2.3.21".to_string(),
        resolved: "2.3.0".to_string(),
        reason: "nearest wins (depth 1 vs 2)".to_string(),
    };

    report.add(twice.clone());
    report.add(twice);

    assert_eq!(report.len(), 1, "one disagreement, however many POMs asked");
}

#[test]
fn a_different_requested_version_is_its_own_conflict() {
    let mut report = Report::new();
    for requested in ["2.3.20", "2.3.21"] {
        report.add(Conflict {
            group: "org.jetbrains.kotlin".to_string(),
            artifact: "kotlin-stdlib".to_string(),
            requested: requested.to_string(),
            resolved: "2.3.0".to_string(),
            reason: "nearest wins (depth 1 vs 2)".to_string(),
        });
    }

    assert_eq!(report.len(), 2, "two versions lost, and both are worth naming");
}
