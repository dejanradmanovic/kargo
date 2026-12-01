//! Run command implementation.

use miette::Result;

use kargo_ops::ops_run::{self, Options};

pub async fn exec(target: Option<&str>, args: &[String], verbose: bool) -> Result<()> {
    let cwd = std::env::current_dir().map_err(kargo_util::errors::KargoError::Io)?;
    let options = Options { target, args, verbose };

    ops_run::run(&cwd, &options, &mut crate::signals::termination()).await
}
