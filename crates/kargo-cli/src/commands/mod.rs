//! Command dispatch and handler modules.

mod add;
mod audit;
mod build;
mod cache;
mod check;
mod clean;
mod completions;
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

/// Route a parsed CLI invocation to the command that implements it.
///
/// Grouped by what the user is doing. Each group answers only for the commands
/// it owns and returns `None` for anything else, so every command belongs to
/// exactly one group and is named in exactly one place.
pub async fn dispatch(cli: Cli) -> Result<()> {
    kargo_util::net::set_offline(cli.offline);
    kargo_util::daemon::set_disabled(cli.no_daemon);

    if let Some(result) = project(&cli).await {
        return result;
    }
    if let Some(result) = compile(&cli).await {
        return result;
    }
    if let Some(result) = dependencies(&cli).await {
        return result;
    }
    if let Some(result) = tooling(&cli).await {
        return result;
    }

    Err(not_implemented())
}

// Creating a project and keeping its directory in order.
async fn project(cli: &Cli) -> Option<Result<()>> {
    let result = match &cli.command {
        Command::New { name, template } => new::exec(name.as_deref(), template.as_deref()).await,
        Command::Init { template } => init::exec(template).await,
        Command::Clean { variant } => clean::exec(variant.as_deref()),
        Command::Env { reveal } => env::exec(*reveal),
        Command::Watch { build_only } => watch::exec(*build_only, cli.verbose).await,
        _ => return None,
    };

    Some(result)
}

// Turning sources into something that runs.
async fn compile(cli: &Cli) -> Option<Result<()>> {
    let result = match &cli.command {
        Command::Build {
            target,
            profile,
            release,
            timings,
            ..
        } => {
            build::exec(&BuildOptions {
                target: target.clone(),
                profile: profile.clone(),
                release: *release,
                timings: *timings,
                offline: cli.offline,
                verbose: cli.verbose,
                quiet: cli.quiet,
            })
            .await
        }
        Command::Run { target, args, .. } => run::exec(target.as_deref(), args, cli.verbose).await,
        Command::Test { target, filter, .. } => test_::exec(target.as_deref(), filter.as_deref(), cli.verbose).await,
        Command::Check { .. } => check::exec(cli.verbose).await,
        _ => return None,
    };

    Some(result)
}

// Everything about what the project depends on.
async fn dependencies(cli: &Cli) -> Option<Result<()>> {
    let result = match &cli.command {
        Command::Add(args) => add::exec(args).await,
        Command::Remove {
            dep,
            dev,
            target,
            flavor,
        } => remove::exec(dep, *dev, target.as_deref(), flavor.as_deref()).await,
        Command::Update { major, dep, dry_run } => update::exec(*major, dep.clone(), *dry_run).await,
        Command::Fetch {
            verify,
            skip_dev,
            dev_only,
        } => {
            fetch::exec(&fetch::Request {
                verbose: cli.verbose,
                verify: *verify,
                skip_dev: *skip_dev,
                dev_only: *dev_only,
            })
            .await
        }
        Command::Lock => lock::exec(cli.verbose).await,
        Command::Tree {
            depth,
            duplicates,
            inverted,
            why,
            conflicts,
            licenses,
        } => tree::exec(*depth, *duplicates, *inverted, why.clone(), *conflicts, *licenses).await,
        Command::Outdated { major } => outdated::exec(*major).await,
        Command::Audit { fail_on } => audit::exec(fail_on.clone()).await,
        _ => return None,
    };

    Some(result)
}

// Managing kargo itself rather than a project.
async fn tooling(cli: &Cli) -> Option<Result<()>> {
    let result = match &cli.command {
        Command::Toolchain { action } => toolchain::exec(action).await,
        Command::SelfCmd { action } => self_::exec(action).await,
        Command::Cache { action } => cache::exec(action).await,
        Command::Completions { shell, install } => completions::exec(*shell, *install),
        _ => return None,
    };

    Some(result)
}

// For a command that parses but is not built yet.
fn not_implemented() -> miette::Report {
    kargo_util::errors::KargoError::NotImplemented {
        what: "This command".to_string(),
        help: "See what works today: \
               https://dejanradmanovic.github.io/kargo/status.html"
            .to_string(),
    }
    .into()
}
