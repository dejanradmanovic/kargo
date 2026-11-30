//! Command dispatch and handler modules.

mod add;
mod audit;
mod build;
mod cache;
mod check;
mod clean;
mod env;
mod fetch;
mod init;
mod lock;
mod new;
mod outdated;
mod remove;
mod run;
mod self_;
mod test_;
mod toolchain;
mod tree;
mod update;
mod watch;

use kargo_ops::ops_build::BuildOptions;
use miette::Result;

use crate::cli::{Cli, Command};

/// Route a parsed CLI invocation to the appropriate command handler.
// #131 baseline, not a reviewed exception: delete with the refactor.
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
pub async fn dispatch(cli: Cli) -> Result<()> {
    match cli.command {
        Command::New { name, template } => new::exec(&name, &template).await,
        Command::Init { template } => init::exec(&template).await,
        Command::Clean { variant } => clean::exec(variant.as_deref()),
        Command::Env { reveal } => env::exec(reveal),
        Command::Toolchain { action } => toolchain::exec(action).await,
        Command::SelfCmd { action } => self_::exec(action).await,
        Command::Build {
            target,
            profile,
            release,
            timings,
            offline,
            ..
        } => {
            build::exec(&BuildOptions {
                target,
                profile,
                release,
                timings,
                offline,
                verbose: cli.verbose,
                quiet: cli.quiet,
            })
            .await
        }
        Command::Run { target, args, .. } => run::exec(target.as_deref(), &args, cli.verbose).await,
        Command::Test { target, filter, .. } => test_::exec(target.as_deref(), filter.as_deref(), cli.verbose).await,
        Command::Check { .. } => check::exec(cli.verbose).await,
        Command::Cache { action } => cache::exec(action).await,
        Command::Add {
            dep,
            dev,
            target,
            flavor,
        } => add::exec(&dep, dev, target.as_deref(), flavor.as_deref()).await,
        Command::Remove {
            dep,
            dev,
            target,
            flavor,
        } => remove::exec(&dep, dev, target.as_deref(), flavor.as_deref()).await,
        Command::Fetch { verify } => fetch::exec(cli.verbose, verify).await,
        Command::Lock => lock::exec(cli.verbose).await,
        Command::Tree {
            depth,
            duplicates,
            inverted,
            why,
            conflicts,
            licenses,
        } => tree::exec(depth, duplicates, inverted, why, conflicts, licenses).await,
        Command::Outdated { major } => outdated::exec(major).await,
        Command::Update { major, dep, dry_run } => update::exec(major, dep, dry_run).await,
        Command::Audit { fail_on } => audit::exec(fail_on).await,
        Command::Watch { build_only } => watch::exec(build_only, cli.verbose).await,
        _ => Err(kargo_util::errors::KargoError::NotImplemented {
            what: "This command".to_string(),
            help: "See what works today: \
                   https://dejanradmanovic.github.io/kargo/status.html"
                .to_string(),
        }
        .into()),
    }
}
