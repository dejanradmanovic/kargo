//! Kargo CLI binary.
//!
//! This is the entry point for the `kargo` command-line tool. It parses
//! arguments with `clap`, applies the invocation's output settings, initializes
//! logging via `tracing`, and dispatches to the appropriate command handler.

mod cli;
mod commands;

use kargo_util::errors::{KargoError, EXIT_FAILURE};

#[tokio::main]
async fn main() {
    // Parsed before logging is set up because `--color` governs both.
    let args = cli::parse();

    kargo_util::ui::init(args.verbosity(), args.color.into());
    install_error_handler();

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

    // The error is reported here rather than by returning it from `main`, so
    // that the exit status can say what kind of failure it was.
    if let Err(report) = commands::dispatch(args).await {
        // `Debug` is miette's rendering entry point: it prints the message,
        // the diagnostic code, and the help line through the installed handler.
        kargo_util::ui::diagnostic(format!("{report:?}").trim_end());
        std::process::exit(exit_code(&report));
    }
}

/// Make miette's reporter follow `--color`, and drop its box-drawing
/// characters on a stream that may not encode them.
///
/// miette decides both for itself, so without this an error stays coloured
/// under `--color never` while every other line obeys the flag. Must run after
/// [`kargo_util::ui::init`], which is what settles the colour question.
fn install_error_handler() {
    let color = console::colors_enabled_stderr();
    let unicode = console::Term::stderr().features().wants_emoji();

    // Fails only if a hook is already set, which cannot happen here.
    let _ = miette::set_hook(Box::new(move |_| {
        Box::new(
            miette::MietteHandlerOpts::new()
                .color(color)
                .unicode(unicode)
                .build(),
        )
    }));
}

/// Map a failure onto its process exit status.
///
/// Anything that is not a [`KargoError`] — a `miette!` bail, a foreign error
/// with no conversion — exits [`EXIT_FAILURE`].
fn exit_code(report: &miette::Report) -> i32 {
    report
        .downcast_ref::<KargoError>()
        .map_or(EXIT_FAILURE, KargoError::exit_code)
}
