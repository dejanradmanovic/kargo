//! The actions of the subcommands that group several operations under one name.
//!
//! Split from the command surface in `cli.rs` rather than nested in it: these
//! are the leaves of `kargo <command> <action>`, and keeping them here leaves
//! that file about the top-level surface alone.

use clap::Subcommand;

#[derive(Subcommand, Debug)]
pub enum PluginAction {
    /// Install a plugin
    Install { name: String },
    /// List installed plugins
    List,
    /// Remove a plugin
    Remove { name: String },
}

#[derive(Subcommand, Debug)]
pub enum TargetAction {
    /// Add a KMP target
    Add { target: String },
    /// List available/active targets
    List,
    /// Remove a target
    Remove { target: String },
}

#[derive(Subcommand, Debug)]
pub enum VariantAction {
    /// List all build variants
    List,
    /// Show variant details
    Info { name: String },
}

#[derive(Subcommand, Debug)]
pub enum FlavorAction {
    /// Add a flavor to a dimension
    Add { dimension: String, name: String },
    /// Remove a flavor
    Remove { dimension: String, name: String },
}

#[derive(Subcommand, Debug)]
pub enum ToolchainAction {
    /// Download and install a Kotlin version (and optionally a JDK or Android SDK)
    Install {
        /// Kotlin version to install (e.g., 2.3.0)
        version: Option<String>,
        /// Install a JDK, optionally specifying the major version (e.g., --jdk 17)
        #[arg(long, num_args = 0..=1, default_missing_value = "21")]
        jdk: Option<String>,
        /// Install the Android SDK, optionally specifying the compile-sdk level (e.g., --android 34)
        #[arg(long, num_args = 0..=1, default_missing_value = "35")]
        android: Option<String>,
    },
    /// List installed toolchains
    List,
    /// Remove a cached toolchain, JDK, or Android SDK
    Remove {
        /// Kotlin version to remove (e.g., 2.3.0)
        version: Option<String>,
        /// Remove a managed JDK by major version (e.g., --jdk 21)
        #[arg(long)]
        jdk: Option<String>,
        /// Remove the managed Android SDK
        #[arg(long)]
        android: bool,
    },
    /// Set default Kotlin version
    Use { version: String },
    /// Print path to active toolchain
    Path,
}

#[derive(Subcommand, Debug)]
pub enum SelfAction {
    /// Update Kargo to the latest version
    Update {
        /// Only check for updates, don't install
        #[arg(long)]
        check: bool,
        /// Update even when a package manager installed this binary
        #[arg(long)]
        force: bool,
    },
    /// Show version, config paths, cache size
    Info,
    /// Clean global caches
    Clean,
}

#[derive(Subcommand, Debug)]
pub enum CacheAction {
    /// Show hit/miss rates and cache size
    Stats,
    /// Clear local build cache
    Clean,
    /// Push build outputs to remote cache
    Push,
    /// Stop the Kotlin compiler daemon
    StopDaemon,
}
