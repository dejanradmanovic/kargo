//! Kotlin compiler orchestration: kotlinc invocation, KSP and KAPT, incremental builds, the unit
//! graph and the build cache.

#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic_in_result_fn)]

pub mod argfile;
pub mod build_cache;
pub mod buildconfig;
pub mod buildtools;
pub mod classpath;
pub mod compose;
pub mod daemon;
pub mod diagnostics;
pub mod dispatch;
pub mod env;
pub mod fingerprint;
pub mod incremental;
pub mod job_queue;
pub mod kotlinc;
pub mod kotlinc_js;
pub mod kotlinc_native;
pub mod plugins;
pub mod source_set_discovery;
pub mod source_set_hierarchy;
mod source_set_override;
pub mod unit;
pub mod unit_graph;
