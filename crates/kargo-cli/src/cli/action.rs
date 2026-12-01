//! The parts of the command surface that are not the top-level list.
//!
//! Mostly the actions of the subcommands that group several operations under
//! one name -- the leaves of `kargo <command> <action>`. One command's
//! argument group lives here too, for the same reason: keeping it out leaves
//! `cli.rs` about the top-level surface alone.

use clap::{Args, Subcommand};

/// The arguments to `kargo add`.
///
/// Its own struct rather than fields on the variant because it has six of
/// them, and because the handler wants the whole group: `commands::add`
/// takes an `&AddArgs` instead of restating the same six parameters.
#[derive(Args, Debug)]
pub struct AddArgs {
    /// Dependency coordinate: group:artifact for the current release, or group:artifact:version to pin one
    pub dep: String,
    /// The version to add, instead of naming it in the coordinate
    #[arg(long)]
    pub version: Option<String>,
    /// Manifest key to file the dependency under, instead of the artifact id
    #[arg(long)]
    pub rename: Option<String>,
    /// Add as dev dependency
    #[arg(long)]
    pub dev: bool,
    /// Add to a specific target
    #[arg(long)]
    pub target: Option<String>,
    /// Add to a specific flavor
    #[arg(long)]
    pub flavor: Option<String>,
}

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
