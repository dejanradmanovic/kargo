//! Dependency resolution engine: Maven-compatible nearest-wins algorithm,
//! transitive dependency resolution, scope propagation, and lockfile management.
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod cache;
pub mod conflict;
pub mod graph;
pub mod resolver;
pub mod version;
