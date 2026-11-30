//! Plugin system: subcommand discovery, Rhai scripting and hook dispatch.

#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod api;
pub mod hooks;
pub mod loader;
pub mod registry;
pub mod sandbox;
