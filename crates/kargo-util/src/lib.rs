//! Shared utilities for the Kargo build tool.
//!
//! This crate provides cross-cutting concerns used by all other Kargo crates:
//! error types, filesystem helpers, cryptographic hashing, process spawning,
//! terminal output, and progress indicators.
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]
// thiserror's Display impl for `Manifest { message }` triggers a
// false-positive `unused_assignments` lint in generated code.
#![allow(unused_assignments)]

pub mod errors;
pub mod fs;
pub mod hash;
pub mod process;
pub mod ui;

use std::path::{Path, PathBuf};

/// Returns the path to the Kargo data directory (`~/.kargo/`).
///
/// `KARGO_HOME` overrides it outright, the way `CARGO_HOME` does for cargo.
/// Everything Kargo installs or caches globally lives under this directory --
/// toolchains, managed JDKs, the build cache, the global config -- so pointing
/// it elsewhere relocates all of them together.
pub fn dirs_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("KARGO_HOME") {
        if !explicit.is_empty() {
            return PathBuf::from(explicit);
        }
    }

    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".kargo")
}
