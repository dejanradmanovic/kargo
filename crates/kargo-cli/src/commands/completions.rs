//! Completions command implementation.

use clap::CommandFactory;
use clap_complete::Shell;
use miette::Result;

use kargo_ops::ops_completions::{self, Location};
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::cli::Cli;

/// The stack the script is rendered on.
///
/// The generators walk the whole command tree, which an unoptimized build
/// measured at between 512 KiB and 1 MiB of stack -- more than what is left of
/// the 1 MiB the main thread gets on `x86_64-pc-windows-msvc`, where it
/// overflowed the stack instead of printing anything. A thread stack is
/// reserved rather than committed, so asking for room costs address space and
/// not memory.
const RENDER_STACK: usize = 8 * 1024 * 1024;

pub fn exec(shell: Shell, install: bool) -> Result<()> {
    let script = generate(shell)?;

    if !install {
        emit(&script);
        return Ok(());
    }

    report(&ops_completions::install(&shell.to_string(), &script)?);
    Ok(())
}

/// Render the completion script for `shell`, on a thread with [`RENDER_STACK`].
fn generate(shell: Shell) -> Result<String> {
    let worker = std::thread::Builder::new()
        .stack_size(RENDER_STACK)
        .spawn(move || render(shell))
        .map_err(KargoError::Io)?;

    // A panic in the generator is a bug; resuming it here reports it the way it
    // would have been reported without the thread in the way.
    Ok(worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
}

fn render(shell: Shell) -> String {
    let mut command = Cli::command();
    let name = command.get_name().to_string();

    let mut script = Vec::new();
    clap_complete::generate(shell, &mut command, name, &mut script);

    // The generators write UTF-8, so the lossy conversion never substitutes.
    String::from_utf8_lossy(&script).into_owned()
}

/// Write the script to stdout, a line at a time.
///
/// `ui::data` is the only path to stdout, and a completion script is exactly
/// the pipeable output stdout is reserved for.
fn emit(script: &str) {
    for line in script.lines() {
        ui::data(line);
    }
}

/// Say where the script went, and what the shell still needs to load it.
fn report(location: &Location) {
    ui::status_success("Installed", &format!("completions to {}", location.path.display()));

    if let Some(activation) = &location.activation {
        ui::note(&format!("add this line to {}:", activation.rc_file));
        ui::note(&format!("  {}", activation.line));
    }
}
