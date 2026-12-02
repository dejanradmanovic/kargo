//! Process spawning: a small builder over `std::process::Command`.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::process::{Command, ExitStatus, Output, Stdio};

use tokio::process::Child;

use crate::errors::KargoError;

/// What a command run by [`CommandBuilder::exec_logging_to`] left behind.
pub struct Logged {
    /// How the child exited.
    pub status: ExitStatus,
    /// Everything it wrote, both streams interleaved as the file received
    /// them.
    pub output: String,
}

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

    /// Execute the command with its output going to `log`, and read it back.
    ///
    /// For a program that may leave a process behind: the child's streams are
    /// a file rather than a pipe, so a grandchild that outlives it cannot hold
    /// Kargo open.
    ///
    /// [`exec`](Self::exec) waits for end-of-file on the pipes it creates, not
    /// merely for the child to exit, and a compiler daemon inherits those
    /// handles and keeps them for as long as it lives -- fifteen minutes by
    /// default. The first build to start one never returned (kargo#219).
    ///
    /// `log` is replaced if it exists, and left behind afterwards: a daemon
    /// holds its handle, so removing it is not the caller's to do.
    pub fn exec_logging_to(&self, log: &Path) -> Result<Logged, KargoError> {
        if let Some(parent) = log.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let out = File::create(log)?;
        let err = out.try_clone()?;

        let mut command = self.command();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        // Non-inheriting for the same reason the daemon's own spawn is: this
        // child may itself start a daemon, and a handle of Kargo's that
        // reaches it is one the daemon keeps.
        let status = spawn_without_inheriting_stdio(&mut command)?.wait()?;

        Ok(Logged {
            status,
            output: std::fs::read_to_string(log).unwrap_or_default(),
        })
    }

    /// Start the command detached, with its output going to `log`.
    ///
    /// For a process meant to outlive this one, such as a compiler daemon:
    /// neither waited for nor killed, holding none of Kargo's streams, and in
    /// a session of its own.
    ///
    /// All three matter. A daemon on Kargo's pipes keeps whatever reads them
    /// waiting for end-of-file long after Kargo has exited -- a shell that
    /// pipes `kargo build` into anything hangs for as long as the daemon lives
    /// -- and a daemon in Kargo's process group takes a Ctrl-C meant for the
    /// build (kargo#219).
    pub fn start_logging_to(&self, log: &Path) -> Result<(), KargoError> {
        if let Some(parent) = log.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let out = File::create(log)?;
        let err = out.try_clone()?;

        let mut command = self.command();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        detach(&mut command);
        // The handle it must not inherit is Kargo's stdout: a daemon holding
        // the shell's pipe leaves `kargo build | grep` waiting for the
        // daemon's whole life.
        spawn_without_inheriting_stdio(&mut command)?;
        Ok(())
    }

    /// Start the command on Kargo's own streams, without waiting for it.
    ///
    /// The child writes straight to the terminal and reads the real stdin, so
    /// its output appears as it is produced and a program that prompts can be
    /// answered. `exec` can do neither: it returns only once the child has
    /// exited, which prints nothing at all for a program that never does, and
    /// it hands the child a closed stdin.
    ///
    /// The handle is tokio's, so that its exit is an event a caller can await
    /// alongside others rather than a flag to poll for. It is also
    /// `kill_on_drop`: a handle that goes out of scope takes the child with
    /// it, which is what keeps a dropped program from outliving Kargo and
    /// holding the port or lock file the next one needs.
    ///
    /// Must be called from within a tokio runtime, which is where the child's
    /// exit is noticed.
    pub fn spawn(&self) -> Result<Child, KargoError> {
        tokio::process::Command::from(self.command())
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(KargoError::from)
    }
}

/// Spawn with Kargo's own standard handles marked non-inheritable.
///
/// Windows hands a child *every* inheritable handle, not only the three the
/// spawn names. So a daemon inherits the pipe Kargo's own stdout is -- and
/// holds it open for its whole life, which leaves `kargo build | grep`
/// waiting for end-of-file long after the build has finished (kargo#219).
///
/// The flag comes off for the length of the spawn and goes straight back on,
/// because Kargo's own output still has to reach that pipe.
#[cfg(windows)]
fn spawn_without_inheriting_stdio(command: &mut Command) -> std::io::Result<std::process::Child> {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};

    let standard = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    for which in standard {
        // SAFETY: both calls take a handle this process owns and no memory.
        // A failure means the handle is not one that can be inherited anyway,
        // which is the state being asked for.
        unsafe {
            let handle = GetStdHandle(which);
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
        }
    }

    let spawned = command.spawn();

    for which in standard {
        // SAFETY: as above.
        unsafe {
            let handle = GetStdHandle(which);
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
    }

    spawned
}

/// Elsewhere a child inherits only what the spawn names, so there is nothing
/// to take away.
#[cfg(not(windows))]
fn spawn_without_inheriting_stdio(command: &mut Command) -> std::io::Result<std::process::Child> {
    command.spawn()
}

/// Put the child outside Kargo's console and process group.
#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;

    /// No console of its own, and none of Kargo's.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    /// Its own group, so a Ctrl-C to the build does not reach it.
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

/// Put the child in a process group of its own, for the reasons the Windows
/// implementation above gives. Its streams are already a file, so the group is
/// all that is left to separate.
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;

    command.process_group(0);
}

impl CommandBuilder {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A program name no machine has, so the spawn fails after everything
    /// around it has happened.
    const MISSING: &str = "kargo-no-such-program-exists";

    #[test]
    fn logging_creates_the_directory_before_spawning() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let log = tmp.path().join("nested").join("deeper").join("run.log");

        let failed = CommandBuilder::new(MISSING).exec_logging_to(&log);

        assert!(failed.is_err(), "there is no such program to run");
        assert!(
            log.is_file(),
            "the child is handed this file, so it cannot be conditional on the directory: {}",
            log.display()
        );
    }

    #[test]
    fn starting_a_long_lived_child_creates_its_log_directory_too() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let log = tmp.path().join("daemon").join("kargo-daemon.log");

        let failed = CommandBuilder::new(MISSING).start_logging_to(&log);

        assert!(failed.is_err(), "there is no such program to start");
        assert!(log.is_file(), "a daemon's log has to exist before it writes to it");
    }

    #[test]
    fn a_command_carries_its_arguments_and_environment() {
        let built = CommandBuilder::new("prog")
            .arg("--one")
            .args(["--two", "--three"])
            .env("KARGO_TEST", "1")
            .cwd("/tmp")
            .command();

        let args: Vec<String> = built.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        assert_eq!(args, vec!["--one", "--two", "--three"], "in the order they were given");
        assert_eq!(built.get_current_dir(), Some(Path::new("/tmp")));
    }
}
