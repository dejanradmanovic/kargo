//! Kotlin toolchain management: compiler auto-download, version switching,
//! JDK discovery, SDK detection (Xcode, Android SDK).
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod discovery;
pub mod download;
pub mod install;
pub mod sdk;
pub mod version;
