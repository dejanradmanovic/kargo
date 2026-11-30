//! The pinned JUnit Platform coordinate.
//!
//! Out here rather than inline because the three constants are public API --
//! `kargo fetch` reads them to pre-download the launcher -- so this asserts
//! the contract a consumer depends on.

use kargo_ops::ops_test::{JUNIT_PLATFORM_GROUP, JUNIT_PLATFORM_STANDALONE, JUNIT_PLATFORM_VERSION};

#[test]
fn the_pinned_junit_platform_coordinate_is_complete() {
    // These three constants are joined into a Maven path, so an empty one
    // would produce a URL that 404s only at run time.
    assert_eq!(JUNIT_PLATFORM_GROUP, "org.junit.platform");
    assert_eq!(JUNIT_PLATFORM_STANDALONE, "junit-platform-console-standalone");
    assert!(
        JUNIT_PLATFORM_VERSION
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())),
        "the pinned version has to be a plain release version, got \
         `{JUNIT_PLATFORM_VERSION}`"
    );
}
