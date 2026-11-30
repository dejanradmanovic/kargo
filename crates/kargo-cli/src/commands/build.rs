//! Build command implementation.

use miette::Result;

use kargo_ops::ops_build::{self, BuildOptions};

// #131 baseline, not a reviewed exception: delete with the refactor.
#[allow(clippy::too_many_arguments)]
pub async fn exec(
    target: Option<&str>,
    profile: Option<&str>,
    release: bool,
    timings: bool,
    offline: bool,
    verbose: bool,
    quiet: bool,
) -> Result<()> {
    let cwd = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    let opts = BuildOptions {
        target: target.map(String::from),
        profile: profile.map(String::from),
        release,
        verbose,
        quiet,
        timings,
        offline,
    };

    let result = ops_build::build(&cwd, &opts).await?;

    if !result.success {
        std::process::exit(kargo_util::errors::EXIT_BUILD);
    }

    Ok(())
}
