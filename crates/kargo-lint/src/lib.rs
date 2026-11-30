//! Lint engine and formatter for Kotlin: tree-sitter parsing, built-in rules, auto-fix and SARIF
//! output.

#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod config;
pub mod formatter;
pub mod linter;
pub mod rules;
