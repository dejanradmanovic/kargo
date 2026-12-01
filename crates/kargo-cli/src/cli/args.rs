//! Argument groups for the commands that take more than a few.
//!
//! A command whose flags outgrow a comfortable variant body gets a struct
//! here, and `cli.rs` names it: `Add(AddArgs)`. Separate from [`action`] on
//! purpose -- that file holds the `kargo <command> <action>` leaves, which are
//! subcommands, and these are arguments. Both exist to leave `cli.rs` about
//! the top-level surface alone.
//!
//! [`action`]: super::action

use clap::Args;

/// The arguments to `kargo add`.
///
/// A struct rather than fields on the variant because the handler wants the
/// whole group: `commands::add` takes an `&AddArgs` instead of restating the
/// same six parameters.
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
