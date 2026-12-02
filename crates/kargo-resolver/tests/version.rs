//! Maven version ordering, SNAPSHOT handling and version ranges.

use kargo_resolver::version::{Range, Version};

#[test]
fn basic_ordering() {
    let v1 = Version::parse("1.0");
    let v2 = Version::parse("2.0");
    assert!(v1 < v2);
}

#[test]
fn three_part_ordering() {
    let v1 = Version::parse("1.0.0");
    let v2 = Version::parse("1.0.1");
    let v3 = Version::parse("1.1.0");
    assert!(v1 < v2);
    assert!(v2 < v3);
}

#[test]
fn qualifier_ordering() {
    let alpha = Version::parse("1.0-alpha");
    let beta = Version::parse("1.0-beta");
    let rc = Version::parse("1.0-rc");
    let release = Version::parse("1.0");
    let sp = Version::parse("1.0-sp");

    assert!(alpha < beta);
    assert!(beta < rc);
    assert!(rc < release);
    assert!(release < sp);
}

#[test]
fn snapshot_before_release() {
    let snap = Version::parse("1.0-SNAPSHOT");
    let rel = Version::parse("1.0");
    assert!(snap < rel);
}

#[test]
fn trailing_zeros_equal() {
    let v1 = Version::parse("1.0");
    let v2 = Version::parse("1.0.0");
    assert_eq!(v1, v2);
}

#[test]
fn numeric_vs_string() {
    let v1 = Version::parse("1.0.0");
    let v2 = Version::parse("1.0.0-jre");
    // Numeric 0 > text qualifier
    assert!(v1 > v2);
}

#[test]
fn guava_style_versions() {
    let v1 = Version::parse("31.0-jre");
    let v2 = Version::parse("32.0-jre");
    assert!(v1 < v2);
}

#[test]
fn is_snapshot() {
    let v = Version::parse("1.0-SNAPSHOT");
    assert!(v.is_snapshot());
    assert_eq!(v.base_version(), "1.0");

    let v2 = Version::parse("1.0.0");
    assert!(!v2.is_snapshot());
}

#[test]
fn version_range_inclusive() {
    let range = Range::parse("[1.0,2.0]").unwrap();
    assert!(range.contains(&Version::parse("1.0")));
    assert!(range.contains(&Version::parse("1.5")));
    assert!(range.contains(&Version::parse("2.0")));
    assert!(!range.contains(&Version::parse("0.9")));
    assert!(!range.contains(&Version::parse("2.1")));
}

#[test]
fn version_range_exclusive_upper() {
    let range = Range::parse("[1.0,2.0)").unwrap();
    assert!(range.contains(&Version::parse("1.0")));
    assert!(range.contains(&Version::parse("1.9.9")));
    assert!(!range.contains(&Version::parse("2.0")));
}

#[test]
fn version_range_open_lower() {
    let range = Range::parse("(,2.0)").unwrap();
    assert!(range.contains(&Version::parse("1.0")));
    assert!(!range.contains(&Version::parse("2.0")));
}

#[test]
fn version_range_exact() {
    let range = Range::parse("[1.5]").unwrap();
    assert!(range.contains(&Version::parse("1.5")));
    assert!(!range.contains(&Version::parse("1.4")));
    assert!(!range.contains(&Version::parse("1.6")));
}

#[test]
fn bare_version_not_a_range() {
    assert!(Range::parse("1.0").is_none());
}

#[test]
fn display() {
    let v = Version::parse("1.8.0");
    assert_eq!(v.to_string(), "1.8.0");
}

//
// Maven compares a version segment by segment, and segments are not all the
// same kind. These cover the kind pairings the simpler tests above never mix:
// a known qualifier against arbitrary text, text against text, and either
// against a missing segment.

#[test]
fn a_numeric_segment_outranks_a_qualifier_or_text_in_the_same_position() {
    assert!(
        Version::parse("1.1") > Version::parse("1.rc"),
        "a numbered revision is a later release than a candidate"
    );
    assert!(
        Version::parse("1.1") > Version::parse("1.ga-patch"),
        "a number outranks arbitrary text"
    );
}

#[test]
fn text_segments_compare_case_insensitively() {
    assert_eq!(
        Version::parse("1.FINAL").cmp(&Version::parse("1.final")),
        std::cmp::Ordering::Equal,
        "Maven treats a qualifier's case as insignificant, so `FINAL` and \
         `final` are the same release"
    );
    assert!(
        Version::parse("1.Alpha-x") < Version::parse("1.beta-x"),
        "text still orders alphabetically once case is folded"
    );
}

#[test]
fn a_pre_release_qualifier_loses_to_arbitrary_text() {
    // `alpha` and `rc` sort below a plain release, and unknown text is treated
    // as a release-level qualifier, so the pre-release loses.
    assert!(Version::parse("1.alpha") < Version::parse("1.wibble"));
    assert!(Version::parse("1.rc") < Version::parse("1.wibble"));
}

#[test]
fn a_post_release_qualifier_beats_arbitrary_text() {
    // `sp` (service pack) sorts above a plain release.
    assert!(
        Version::parse("1.sp") > Version::parse("1.wibble"),
        "a service pack is published after the release it patches"
    );
}

#[test]
fn a_missing_segment_is_compared_as_a_release() {
    assert!(
        Version::parse("1.0") > Version::parse("1.0-alpha"),
        "nothing where a pre-release qualifier could be means the release itself"
    );
    assert!(
        Version::parse("1.0") < Version::parse("1.0-sp"),
        "and it still precedes a service pack"
    );
    assert!(
        Version::parse("1.0") > Version::parse("1.0-wibble"),
        "arbitrary trailing text sorts below the bare release"
    );
}

#[test]
fn an_empty_version_parses_and_compares() {
    let empty = Version::parse("");

    assert_eq!(
        empty.cmp(&Version::parse("0")),
        std::cmp::Ordering::Equal,
        "a missing version and a zero version are indistinguishable to Maven"
    );
    assert!(empty < Version::parse("1"), "and both precede any real version");
}

#[test]
fn separators_do_not_change_the_ordering() {
    assert_eq!(
        Version::parse("1.0-1").cmp(&Version::parse("1.0.1")),
        std::cmp::Ordering::Equal,
        "a dash and a dot both start a new segment"
    );
}

#[test]
fn a_range_excludes_a_version_below_its_lower_bound() {
    let range = Range::parse("[1.5,2.0)").expect("a range");

    assert!(!range.contains(&Version::parse("1.4")));
    assert!(range.contains(&Version::parse("1.5")));
}

#[test]
fn an_exclusive_lower_bound_excludes_the_bound_itself() {
    let range = Range::parse("(1.0,2.0]").expect("a range");

    assert!(
        !range.contains(&Version::parse("1.0")),
        "`(` means strictly greater than"
    );
    assert!(range.contains(&Version::parse("1.0.1")));
    assert!(
        range.contains(&Version::parse("2.0")),
        "`]` means the upper bound is included"
    );
}

#[test]
fn an_open_upper_bound_accepts_anything_above_the_lower_one() {
    let range = Range::parse("[2.0,)").expect("a range");

    assert!(!range.contains(&Version::parse("1.9")));
    assert!(range.contains(&Version::parse("2.0")));
    assert!(range.contains(&Version::parse("99.0")));
}

#[test]
fn an_open_lower_bound_accepts_anything_below_the_upper_one() {
    let range = Range::parse("(,1.5]").expect("a range");

    assert!(range.contains(&Version::parse("0.1")));
    assert!(range.contains(&Version::parse("1.5")));
    assert!(!range.contains(&Version::parse("1.6")));
}

#[test]
fn an_exact_range_contains_only_that_version() {
    let range = Range::parse("[1.2.3]").expect("a pinned range");

    assert!(range.contains(&Version::parse("1.2.3")));
    assert!(!range.contains(&Version::parse("1.2.4")));
    assert!(!range.contains(&Version::parse("1.2.2")));
}

#[test]
fn a_snapshot_is_contained_by_a_range_spanning_its_base_version() {
    let range = Range::parse("[1.0,2.0)").expect("a range");

    assert!(
        range.contains(&Version::parse("1.5-SNAPSHOT")),
        "a snapshot of 1.5 is still within a range that spans 1.5"
    );
}

#[test]
fn a_hard_pin_names_exactly_one_version() {
    let range = Range::parse("[2.6.1]").expect("a hard pin is a range");

    assert_eq!(range.pinned(), Some("2.6.1"), "the one version the range admits");
}

#[test]
fn a_hard_pin_keeps_the_version_text_it_was_given() {
    for spec in ["[1.7.1]", "[ 1.7.1 ]"] {
        assert_eq!(
            Range::parse(spec).and_then(|r| r.pinned().map(ToString::to_string)),
            Some("1.7.1".to_string()),
            "`{spec}` pins 1.7.1"
        );
    }
}

#[test]
fn a_range_admitting_more_than_one_version_is_not_pinned() {
    for spec in ["[1.0,2.0)", "[1.0,]", "(,2.0)", "[1.0,2.0]"] {
        assert!(
            Range::parse(spec).expect("a range").pinned().is_none(),
            "`{spec}` needs the version listing resolution does not fetch, so it \
             must not be mistaken for a pin"
        );
    }
}

#[test]
fn a_bare_version_is_not_a_range_at_all() {
    assert!(Range::parse("2.6.1").is_none(), "a plain version is not re-spelled");
}
