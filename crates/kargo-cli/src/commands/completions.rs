//! Completions command implementation.

use clap::CommandFactory;
use clap_complete::Shell;
use miette::Result;

use kargo_util::ui;

use crate::cli::Cli;

pub fn exec(shell: Shell) -> Result<()> {
    let mut command = Cli::command();
    let name = command.get_name().to_string();

    let mut script = Vec::new();
    clap_complete::generate(shell, &mut command, name, &mut script);

    // Emitted line by line because `ui::data` is the only path to stdout, and a
    // completion script is exactly the pipeable output stdout is reserved for.
    // The generators write UTF-8, so the lossy conversion never substitutes.
    for line in String::from_utf8_lossy(&script).lines() {
        ui::data(line);
    }

    Ok(())
}
