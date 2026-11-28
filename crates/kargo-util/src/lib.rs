//! Shared utilities for the Kargo build tool.
//!
//! This crate provides cross-cutting concerns used by all other Kargo crates:
//! error types, filesystem helpers, cryptographic hashing, process spawning,
//! terminal output, and progress indicators.

// thiserror's Display impl for `Manifest { message }` triggers a
// false-positive `unused_assignments` lint in generated code.
#![allow(unused_assignments)]

pub mod errors;
pub mod fs;
pub mod hash;
pub mod process;
pub mod ui;

/// Former name of [`ui`]. Kept until the remaining call sites move over in the
/// output sweep, so that rename and behaviour changes land in separate commits.
pub use crate::ui as progress;

use std::path::{Path, PathBuf};

/// Returns the path to the Kargo data directory (`~/.kargo/`).
pub fn dirs_path() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".kargo")
}
