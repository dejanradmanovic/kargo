//! Turning the operating system's stop request into something a command can
//! await.
//!
//! The platform side lives here rather than in `kargo-ops` for the same reason
//! the `notify` watcher does: the operations take a channel and stay portable.

use kargo_ops::ops_run::Stop;

/// A [`Stop`] that carries one request when the operating system asks Kargo to
/// terminate.
///
/// Ctrl-C is deliberately not handled: it reaches the whole process group, so
/// the program dies alongside Kargo and there is nothing left to orphan, and
/// intercepting it would only delay the exit the user just asked for -- by a
/// whole compile, if a build happens to be in flight. A supervisor's SIGTERM
/// reaches Kargo alone, and that is the one that used to leave a program
/// running and holding its port (kargo#187).
pub fn termination() -> Stop {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

    tokio::spawn(async move {
        match terminated().await {
            Ok(()) => {
                let _ = tx.send(());
            }
            Err(e) => {
                kargo_util::ui::status_warn("Warning", &format!("cannot listen for a stop signal: {e}"));
                // Holds the sender rather than dropping it, which `Stop`
                // relies on: a closed channel must not read as a request.
                std::future::pending::<()>().await;
            }
        }
    });

    Stop::new(rx)
}

/// Resolve when the process is asked to terminate.
#[cfg(unix)]
async fn terminated() -> std::io::Result<()> {
    use tokio::signal::unix::{signal, SignalKind};

    signal(SignalKind::terminate())?.recv().await;
    Ok(())
}

/// Resolve when the console Kargo is attached to is closing.
///
/// Windows has no SIGTERM; closing the console is the request that arrives
/// instead, and it comes with a few seconds before the process is killed
/// regardless.
#[cfg(windows)]
async fn terminated() -> std::io::Result<()> {
    tokio::signal::windows::ctrl_close()?.recv().await;
    Ok(())
}
