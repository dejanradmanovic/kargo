//! Operation: the build-and-run cycle behind `kargo watch`.
//!
//! The file watching itself stays in `kargo-cli`, which owns the `notify`
//! setup the way it owns clap. What lives here is the cycle that wires
//! [`ops_build`] to [`ops_run`]: build, start the program, and on the next
//! change stop it, rebuild, and start it again.

use std::path::Path;
use std::time::Duration;

use kargo_util::ui;
use tokio::sync::mpsc::UnboundedReceiver as Receiver;

use crate::ops_build::{self, BuildOptions};
use crate::ops_run::{self, Program};

/// How long to wait for a burst of saves to settle.
///
/// An editor writes a file in several operations, and a formatter-on-save adds
/// more; without this each one would start its own build.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// What a session does on each change.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Build only, never run. The program side of the cycle is skipped.
    pub build_only: bool,
    /// Pass `--verbose` down to each build.
    pub verbose: bool,
}

/// The two interruptions a cycle waits on.
///
/// Both are fed by `kargo-cli`, which owns the platform side of each: `notify`
/// for the file changes, the termination signal for the stop.
pub struct Signals {
    /// A file worth rebuilding for changed.
    pub changes: Receiver<()>,
    /// The operating system asked Kargo to stop.
    pub stop: Receiver<()>,
}

/// Build and run the project, and keep doing it until asked to stop.
///
/// A session ends two ways: the stop signal, or the change sender being
/// dropped, which is the caller's watcher going away. Either way the program
/// still running is stopped before this returns, which is the difference
/// between a clean exit and a service left holding its port.
pub async fn cycle(project_dir: &Path, signals: &mut Signals, options: &Options) {
    let mut program = run_cycle(project_dir, options).await;

    while next_change(signals, &mut program).await {
        tokio::time::sleep(DEBOUNCE).await;
        while signals.changes.try_recv().is_ok() {}

        // Before the clear, so the line survives in a redirected log and marks
        // where the previous program's output ends.
        stop(program.take()).await;

        // Deferred, so the cycle that is being replaced stays on screen until
        // there is a line to replace it with, and a redirected stream keeps its
        // history instead of taking an escape sequence.
        ui::clear_before_next_line();
        ui::status("Detected", &format!("change at {}, rebuilding...", local_time()));
        program = run_cycle(project_dir, options).await;
    }

    stop(program).await;
}

/// What a cycle leaves running between changes, and which may end by itself.
///
/// The cycle does not care what it is racing the file watcher against, only
/// that the thing it started will end one day and will say so when it does.
/// [`Program`] is the only one in production; a test substitutes a bare future
/// and exercises the race without starting a process.
trait Running {
    /// Resolve once it has ended, having reported how.
    fn ended(&mut self) -> impl std::future::Future<Output = ()>;
}

impl Running for Program {
    fn ended(&mut self) -> impl std::future::Future<Output = ()> {
        self.exited()
    }
}

/// Wait for the next change, reporting the program's exit the moment it
/// happens. False when the session is over and no further change can arrive.
///
/// Racing the change against the program's end is what makes a crash visible.
/// Waiting on the channel alone would leave a program that died looking
/// exactly like one still serving, until some later save happened to reveal it
/// -- and that save is the one moment the developer is thinking about their
/// edit rather than the program.
async fn next_change<R: Running>(signals: &mut Signals, program: &mut Option<R>) -> bool {
    loop {
        let Some(running) = program.as_mut() else {
            return tokio::select! {
                change = signals.changes.recv() => change.is_some(),
                () = requested(&mut signals.stop) => false,
            };
        };

        tokio::select! {
            change = signals.changes.recv() => return change.is_some(),
            () = requested(&mut signals.stop) => return false,
            () = running.ended() => {
                // Nothing left to stop next cycle, and the session continues:
                // the fix is the next change.
                *program = None;
                ui::status("Watching", "for changes...");
            }
        }
    }
}

/// Resolve only when a stop is actually requested.
///
/// A closed stop channel means no request can ever arrive, which must not read
/// as one: the session outlives whoever was listening for the signal.
async fn requested(stop: &mut Receiver<()>) {
    if stop.recv().await.is_none() {
        std::future::pending::<()>().await;
    }
}

/// Build, then start the program and hand it back still running.
///
/// The program is not awaited: a server never exits, and waiting for one here
/// left the watcher dead to every change that followed (kargo#187). The
/// "Watching" line comes before the program starts so that the program's own
/// output is the last thing on screen, where a developer looks for it.
async fn run_cycle(project_dir: &Path, options: &Options) -> Option<Program> {
    let built = build(project_dir, options.verbose).await;
    ui::status("Watching", "for changes...");

    if !built || options.build_only {
        return None;
    }
    start(project_dir, options.verbose).await
}

/// Build the project, reporting a failure instead of propagating it: a session
/// has to outlive a broken build, since fixing it is the next change.
async fn build(project_dir: &Path, verbose: bool) -> bool {
    let options = BuildOptions {
        verbose,
        ..Default::default()
    };

    match ops_build::build(project_dir, &options).await {
        Ok(result) => result.success,
        Err(e) => {
            ui::status_warn("Error", &format!("{e}"));
            false
        }
    }
}

/// Start the program, reporting a failure the same way.
async fn start(project_dir: &Path, verbose: bool) -> Option<Program> {
    match ops_run::start(project_dir, None, &[], verbose).await {
        Ok(program) => Some(program),
        Err(e) => {
            ui::status_warn("Error", &format!("{e}"));
            None
        }
    }
}

/// Stop the program the previous cycle started, if it is still up.
async fn stop(program: Option<Program>) {
    if let Some(mut program) = program {
        if let Err(e) = program.stop().await {
            ui::status_warn("Error", &format!("{e}"));
        }
    }
}

/// The local time, to the second.
///
/// Every cycle is stamped with it: a session clears the screen on each change,
/// so without the time there is nothing to say whether the build on screen is
/// the one the last save triggered or the one before it.
fn local_time() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

// Every item here is private, and between them they are the whole of what a
// watch session does between changes, so the tests live beside them.
#[cfg(test)]
mod tests {
    use super::*;

    use tokio::sync::mpsc::{self, UnboundedSender as Sender};

    /// A project directory with no manifest, which every build against it
    /// fails on before it can look for a toolchain. That is what keeps these
    /// tests off the network: `preflight` reads `Kargo.toml` first.
    fn unbuildable() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temp dir is available")
    }

    /// Senders for a session's two channels, held so that neither reads as
    /// closed, with the signals for the cycle under test.
    struct Wired {
        changes: Sender<()>,
        stop: Sender<()>,
        signals: Signals,
    }

    fn wired() -> Wired {
        let (changes, changes_rx) = mpsc::unbounded_channel();
        let (stop, stop_rx) = mpsc::unbounded_channel();
        Wired {
            changes,
            stop,
            signals: Signals {
                changes: changes_rx,
                stop: stop_rx,
            },
        }
    }

    /// A stand-in for the program, which ends after a given delay. Lets the
    /// race be exercised at channel speed instead of process speed;
    /// `Program::exited` itself is covered in `ops_run`.
    struct Ends(Duration);

    impl Running for Ends {
        fn ended(&mut self) -> impl std::future::Future<Output = ()> {
            tokio::time::sleep(self.0)
        }
    }

    /// Still running when the test is over.
    fn serving() -> Option<Ends> {
        Some(Ends(Duration::from_secs(60)))
    }

    /// Fail the test rather than hang it: every wait here is supposed to be
    /// settled by a dropped sender or a killed child within moments.
    async fn within<F: std::future::Future>(future: F) -> F::Output {
        tokio::time::timeout(Duration::from_secs(30), future)
            .await
            .expect("the session should have settled long before this")
    }

    #[tokio::test]
    async fn a_build_that_cannot_run_is_reported_rather_than_propagated() {
        let project = unbuildable();

        assert!(
            !build(project.path(), false).await,
            "a session that died on the first broken build could never see the fix"
        );
    }

    #[tokio::test]
    async fn a_failed_build_leaves_no_program_to_stop() {
        let project = unbuildable();

        assert!(
            run_cycle(project.path(), &Options::default()).await.is_none(),
            "running a build that failed would report something the sources do not say"
        );
    }

    #[tokio::test]
    async fn build_only_never_starts_the_program() {
        let project = unbuildable();
        let options = Options {
            build_only: true,
            verbose: false,
        };

        assert!(
            run_cycle(project.path(), &options).await.is_none(),
            "--build-only is a build, and nothing else"
        );
    }

    #[tokio::test]
    async fn a_program_that_could_not_start_is_reported() {
        let project = unbuildable();

        assert!(
            start(project.path(), false).await.is_none(),
            "there is no project here to run, which the session reports and survives"
        );
    }

    #[tokio::test]
    async fn stopping_nothing_is_not_an_error() {
        stop(None).await;
    }

    #[tokio::test]
    async fn a_closed_change_sender_ends_the_wait() {
        let mut w = wired();
        drop(w.changes);

        assert!(
            !within(next_change(&mut w.signals, &mut None::<Ends>)).await,
            "the watcher is gone, so no change can ever arrive again"
        );
    }

    #[tokio::test]
    async fn a_closed_change_sender_ends_it_with_the_program_still_running() {
        let mut w = wired();
        drop(w.changes);

        assert!(
            !within(next_change(&mut w.signals, &mut serving())).await,
            "a session whose watcher is gone is over, running program or not"
        );
    }

    #[tokio::test]
    async fn a_change_while_nothing_runs_starts_another_cycle() {
        let mut w = wired();
        w.changes.send(()).expect("the receiver is alive");

        assert!(
            within(next_change(&mut w.signals, &mut None::<Ends>)).await,
            "a save with no program running still has to rebuild"
        );
    }

    #[tokio::test]
    async fn a_change_wins_over_the_program_that_is_still_running() {
        let mut w = wired();
        let mut program = serving();
        w.changes.send(()).expect("the receiver is alive");

        assert!(
            within(next_change(&mut w.signals, &mut program)).await,
            "a save during a run is a rebuild"
        );
        assert!(
            program.is_some(),
            "the program is still up, and the cycle has to be handed it to stop"
        );
    }

    /// The point of racing the change against the program: its end is noticed
    /// and reported without a file change, and the session waits on for one.
    #[tokio::test]
    async fn a_program_that_ended_is_reported_without_waiting_for_a_change() {
        let mut w = wired();
        let mut program = Some(Ends(Duration::ZERO));

        // Both senders are held open and silent, so nothing can end this wait:
        // the timeout expiring is the assertion that the session continues.
        let settled = tokio::time::timeout(Duration::from_secs(1), next_change(&mut w.signals, &mut program)).await;

        assert!(
            settled.is_err(),
            "a program ending is not a reason to stop watching for the fix"
        );
        assert!(
            program.is_none(),
            "the exit has to have been noticed and reported along the way, or a \
             crashed program stays invisible until the next save"
        );
    }

    /// A stop request has to reach the cycle, because the cycle is what holds
    /// the program. Killing Kargo instead leaves the service it started
    /// running, still holding the port the next run needs.
    #[tokio::test]
    async fn a_stop_request_ends_the_session_with_the_program_running() {
        let mut w = wired();
        let mut program = serving();
        w.stop.send(()).expect("the receiver is alive");

        assert!(
            !within(next_change(&mut w.signals, &mut program)).await,
            "a termination signal ends the session rather than starting a cycle"
        );
        assert!(
            program.is_some(),
            "the program is handed back for the cycle to stop on its way out"
        );
    }

    #[tokio::test]
    async fn a_stop_request_ends_the_session_with_nothing_running() {
        let mut w = wired();
        w.stop.send(()).expect("the receiver is alive");

        assert!(
            !within(next_change(&mut w.signals, &mut None::<Ends>)).await,
            "a termination signal between programs still ends the session"
        );
    }

    /// A stop channel nobody can send on must not read as a stop: a signal
    /// listener that failed to register would otherwise end the session at
    /// once, every time.
    #[tokio::test]
    async fn a_closed_stop_sender_is_not_a_stop_request() {
        let mut w = wired();
        drop(w.stop);
        let mut program = serving();

        let settled = tokio::time::timeout(Duration::from_secs(1), next_change(&mut w.signals, &mut program)).await;

        assert!(
            settled.is_err(),
            "no stop can ever arrive on a closed channel, which is not the same \
             as one having arrived"
        );
    }

    #[tokio::test]
    async fn a_session_runs_a_cycle_per_change_and_ends_with_its_watcher() {
        let project = unbuildable();
        let Wired {
            changes,
            stop: _stop,
            mut signals,
        } = wired();
        changes.send(()).expect("the receiver is alive");
        drop(changes);

        within(cycle(project.path(), &mut signals, &Options::default())).await;
    }

    #[tokio::test]
    async fn a_session_asked_to_stop_ends_and_stops_what_it_started() {
        let project = unbuildable();
        let Wired {
            changes: _changes,
            stop,
            mut signals,
        } = wired();
        stop.send(()).expect("the receiver is alive");

        within(cycle(project.path(), &mut signals, &Options::default())).await;
    }

    #[test]
    fn a_cycle_is_stamped_with_a_wall_clock_time() {
        let stamp = local_time();

        let fields: Vec<&str> = stamp.split(':').collect();
        assert_eq!(fields.len(), 3, "hours, minutes and seconds, got {stamp:?}");
        assert!(
            fields
                .iter()
                .all(|f| f.len() == 2 && f.chars().all(|c| c.is_ascii_digit())),
            "a zero-padded time is what makes two cycles comparable at a glance, got {stamp:?}"
        );
    }
}
