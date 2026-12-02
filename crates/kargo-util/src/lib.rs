//! Shared utilities for the Kargo build tool.
//!
//! This crate provides cross-cutting concerns used by all other Kargo crates:
//! error types, filesystem helpers, cryptographic hashing, process spawning,
//! terminal output, progress indicators, and whether this invocation may use
//! the network.
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]
// thiserror's Display impl for `Manifest { message }` triggers a
// false-positive `unused_assignments` lint in generated code.
#![allow(unused_assignments)]

pub mod daemon;
pub mod errors;
pub mod fs;
pub mod hash;
pub mod net;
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

    home_path().join(".kargo")
}

/// Returns the user's home directory.
///
/// `USERPROFILE` is the Windows spelling of `HOME`. Neither being set leaves
/// the current directory, which keeps the caller from having to decide what a
/// machine with no home means.
pub fn home_path() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    Path::new(&home).to_path_buf()
}
