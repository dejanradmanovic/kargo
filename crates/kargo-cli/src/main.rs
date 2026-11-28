//! Kargo CLI binary.
//!
//! This is the entry point for the `kargo` command-line tool. It parses
//! arguments with `clap`, applies the invocation's output settings, initializes
//! logging via `tracing`, and dispatches to the appropriate command handler.

mod cli;
mod commands;

use miette::Result;

#[tokio::main]
async fn main() -> Result<()> {
    // Parsed before logging is set up because `--color` governs both.
    let args = cli::parse();

    kargo_util::ui::init(args.verbosity(), args.color.into());

    tracing_subscriber::fmt()
        // Logs are diagnostics, so they belong on stderr with the rest of the
        // status output; stdout carries only pipeable command output.
        .with_writer(std::io::stderr)
        .with_ansi(console::colors_enabled_stderr())
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    commands::dispatch(args).await
}
