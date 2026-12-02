//! Argument files for compiler invocations.
//!
//! Windows caps a command line at 8191 characters, and `cmd.exe` is in the
//! path because a Kotlin launcher is a `.bat`, so a `-classpath` plus one
//! argument per source file fails with `The command line is too long.` before
//! the compiler sees anything. Every compiler Kargo spawns is handed an
//! `@<file>` instead of its arguments.
//!
//! Keep a `tracing::debug!` of the arguments at each call site: once they are
//! in a file they no longer show up in a process listing, and that log line is
//! the only way left to see what the compiler was actually given.

use std::path::Path;

use kargo_util::errors::KargoError;

/// Write `args` to `path`, one argument per line, and return the `@<path>`
/// argument that hands the file to a compiler.
///
/// Creates the parent directory if it is missing.
///
/// # Errors
///
/// `KargoError::Io` if the parent directory or the file cannot be written.
pub fn write(path: &Path, args: &[String]) -> Result<String, KargoError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(KargoError::Io)?;
    }
    let rendered: Vec<String> = args.iter().map(|arg| line(arg)).collect();
    std::fs::write(path, rendered.join("\n")).map_err(KargoError::Io)?;
    Ok(format!("@{}", path.display()))
}

/// Render one argument for a compiler argfile.
///
/// The parser splits on whitespace and unescapes backslashes inside quotes but
/// not outside, so an argument with a space has to be quoted *and* doubled, and
/// one without must not be quoted at all.
pub fn line(arg: &str) -> String {
    if !arg.chars().any(char::is_whitespace) {
        return arg.to_string();
    }
    let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
