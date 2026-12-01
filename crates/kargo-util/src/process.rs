//! Process spawning: a small builder over `std::process::Command`.

use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use crate::errors::KargoError;

/// Builder for constructing and executing external processes.
///
/// Provides a fluent API for setting program, arguments, environment variables, and working directory.
pub struct CommandBuilder {
    program: String,
    args: Vec<String>,
    env: HashMap<String, String>,
    cwd: Option<String>,
}

impl CommandBuilder {
    /// Create a new builder for the given program.
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: HashMap::new(),
            cwd: None,
        }
    }

    /// Append a single argument.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Append multiple arguments.
    pub fn args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Set an environment variable for the child process.
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Set the working directory for the child process.
    pub fn cwd(mut self, dir: impl Into<String>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    /// Execute the command and return its output.
    ///
    /// Waits for the child to exit, draining both of its pipes into memory.
    /// For a program that may not exit on its own, or whose output should
    /// appear while it runs, use [`spawn`](Self::spawn) instead.
    pub fn exec(&self) -> Result<Output, KargoError> {
        self.command().output().map_err(KargoError::from)
    }

    /// Start the command on Kargo's own streams, without waiting for it.
    ///
    /// The child writes straight to the terminal and reads the real stdin, so
    /// its output appears as it is produced and a program that prompts can be
    /// answered. `exec` can do neither: it returns only once the child has
    /// exited, which prints nothing at all for a program that never does, and
    /// it hands the child a closed stdin.
    pub fn spawn(&self) -> Result<Child, KargoError> {
        self.command()
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(KargoError::from)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        if let Some(ref dir) = self.cwd {
            cmd.current_dir(Path::new(dir));
        }
        cmd
    }
}
