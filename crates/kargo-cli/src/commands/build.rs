//! Build command implementation.

use miette::Result;

use kargo_ops::ops_build::{self, BuildOptions};

pub async fn exec(opts: &BuildOptions) -> Result<()> {
    let cwd = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;

    let result = ops_build::build(&cwd, opts).await?;

    if !result.success {
        std::process::exit(kargo_util::errors::EXIT_BUILD);
    }

    Ok(())
}
