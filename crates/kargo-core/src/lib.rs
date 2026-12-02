//! Core data types for the Kargo build tool.
//!
//! This crate defines the fundamental types that represent a Kargo project:
//! manifest parsing, packages, workspaces, targets, source sets, dependencies,
//! profiles, build flavors and variants, version catalogs, lockfiles,
//! configuration, local properties, and the project-local `.kargo/` layout.
//!
//! This crate is intentionally free of async code and network I/O.
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod config;
pub mod defaults;
pub mod dependency;
pub mod flavor;
pub mod lockfile;
pub mod manifest;
pub mod package;
pub mod profile;
pub mod project;
pub mod properties;
pub mod source_set;
pub mod target;
pub mod template;
pub mod version_catalog;
pub mod workspace;
