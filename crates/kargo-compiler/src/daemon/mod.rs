//! The compiler daemon: a JVM that outlives one build.
//!
//! Both compiler backends can use one, by different means: the build-tools
//! backend asks the API for a daemon execution policy, and the `kotlinc` path
//! goes through [`client`], the daemon client the Kotlin distribution ships.
//! What they share is this module -- the identity that decides which daemon a
//! build may reuse, the lifecycle Kargo gives it, and the run directory that
//! makes it findable afterwards.
//!
//! Compiling in a fresh JVM pays Kotlin compiler startup every time,
//! and the compiler is a large Java program whose steady-state throughput is
//! far above its cold throughput -- so an edit-build loop that starts cold
//! never reaches that steady state. A daemon keeps one warm compiler across
//! builds and the shim talks to it.
//!
//! Kargo gives the daemon its run directory rather than taking the default,
//! because that directory is both where the daemon lives and how Kargo finds
//! it again: [`running`] and `kargo cache stop-daemon` read it.

pub mod client;

use std::path::{Path, PathBuf};
use std::time::Duration;

use kargo_util::errors::KargoError;

/// The prefix on every file Kargo itself puts in a run directory.
///
/// A daemon advertises itself with a run file of its own naming, so anything
/// carrying this prefix is Kargo's and not evidence of a daemon.
pub(super) const OURS: &str = "kargo-";

// Kargo's own file in a run directory, naming what the daemon was started for.
// Not a run file: the daemon neither writes nor reads it.
const MARKER: &str = "kargo-daemon";

/// The file whose existence keeps the daemon alive.
///
/// The daemon shuts down when its initiator's marker disappears, which is how
/// one started by an IDE or by Gradle dies with it. A daemon the Kotlin daemon
/// *client* starts therefore dies when that client exits -- seconds later,
/// before the next build can reuse it. So Kargo starts the daemon itself and
/// names this file as the initiator: Kargo creates it, leaves it, and
/// `kargo cache stop-daemon` removes it.
pub const INITIATOR: &str = "kargo-initiator";

/// Where a daemon Kargo started writes what it says on startup.
pub const LOG: &str = "kargo-daemon.log";

/// How long a daemon stays alive with nothing to do.
///
/// Long enough to cover an edit-build loop and a pause in it; short enough
/// that a one-off build does not leave a JVM holding memory for the rest of
/// the day. A build that wants none at all turns the daemon off rather than
/// shortening this.
pub const DEFAULT_IDLE: Duration = Duration::from_secs(15 * 60);

/// What makes one daemon a different daemon.
///
/// A daemon is a JVM holding a loaded compiler, so everything that decides
/// *which* compiler, or *which* JVM it loaded into, has to key the run
/// directory. Reuse across any of these would hand a build a compiler it did
/// not ask for -- a different Kotlin, a JDK it is not meant to target, a heap
/// it was told not to use -- and none of it is visible from inside the daemon.
///
/// What is deliberately *not* here: the classpath, the argument list and the
/// sources. Those differ between builds that share a daemon quite legitimately,
/// and they invalidate the
/// [incremental state](crate::buildtools::state) instead.
pub struct Identity<'a> {
    /// The compiler version the daemon holds.
    pub kotlin_version: &'a str,
    /// The JDK the daemon runs on.
    pub jdk_home: &'a Path,
    /// The JVM arguments it was started with.
    pub jvm_args: &'a [String],
}

impl Identity<'_> {
    /// The run directory for this identity: `<kargo home>/daemon/<key>`.
    ///
    /// A digest rather than a readable path, because a readable one would have
    /// to leave something out -- a JDK path does not fit in a directory name
    /// -- and leaving something out is how a daemon gets reused for a build it
    /// cannot serve. [`describe`](Self::describe) is written inside it so the
    /// directory can still say what it holds.
    pub fn run_dir(&self) -> PathBuf {
        kargo_util::dirs_path().join("daemon").join(self.key())
    }

    /// What this daemon is, in the words a report would use.
    pub fn describe(&self) -> String {
        let mut description = format!("Kotlin {}, JDK at {}", self.kotlin_version, self.jdk_home.display());
        if !self.jvm_args.is_empty() {
            description.push_str(&format!(" ({})", self.jvm_args.join(" ")));
        }
        description
    }

    fn key(&self) -> String {
        let mut digest = kargo_util::hash::sha256_bytes(self.describe().as_bytes());
        digest.truncate(16);
        digest
    }
}

/// The daemon to compile in, and the lifecycle Kargo gives it.
#[derive(Debug, Clone)]
pub struct Daemon {
    /// The run directory, which is also how Kargo finds the daemon again.
    pub run_dir: PathBuf,
    /// How long it stays alive with nothing to do.
    pub idle: Duration,
    /// Extra JVM arguments for the daemon process, if any are configured.
    pub jvm_args: Vec<String>,
    /// What it holds, in the words a report would use. Written into the run
    /// directory when the daemon is started, since the key that names that
    /// directory is a digest and says nothing.
    pub description: String,
}

impl Daemon {
    /// A daemon known only by where it runs.
    ///
    /// For stopping one: a stop needs the run directory and nothing else, and
    /// the identity that started it cannot be reconstructed from the digest
    /// that names it.
    pub fn at(run_dir: PathBuf) -> Self {
        Self {
            run_dir,
            idle: DEFAULT_IDLE,
            jvm_args: Vec::new(),
            description: String::new(),
        }
    }

    /// The daemon for one identity, with Kargo's own lifecycle.
    pub fn for_identity(identity: &Identity<'_>) -> Self {
        Self {
            run_dir: identity.run_dir(),
            idle: DEFAULT_IDLE,
            jvm_args: identity.jvm_args.to_vec(),
            description: identity.describe(),
        }
    }
}

/// Record what a run directory holds, beside the daemon that holds it.
///
/// Written when the daemon is started, which is the only moment Kargo knows
/// both the directory and what went into it. A marker that cannot be written
/// costs a line in a report, so it is never worth failing a build over.
///
/// # Errors
///
/// `KargoError::Io` if the run directory or the marker cannot be written.
pub fn mark(run_dir: &Path, description: &str) -> miette::Result<()> {
    std::fs::create_dir_all(run_dir).map_err(KargoError::Io)?;
    std::fs::write(run_dir.join(MARKER), description).map_err(KargoError::Io)?;
    Ok(())
}

/// Every daemon that looks alive, described as its marker records it.
///
/// Read from the run directories, because that is all Kargo has. A daemon
/// advertises itself by a run file and removes it on shutdown, so the file's
/// presence is the signal -- one left behind by a killed daemon reads as
/// running until something tries to use it, which is why this is only ever
/// reported and never relied on.
pub fn running() -> Vec<String> {
    let mut descriptions: Vec<String> = live().iter().map(|dir| describe(dir)).collect();
    descriptions.sort();
    descriptions
}

/// Every run directory holding a daemon that looks alive.
///
/// What `kargo cache stop-daemon` walks: a stop is addressed to a run
/// directory, so this is the whole of what it needs to know.
pub fn live() -> Vec<PathBuf> {
    let root = kargo_util::dirs_path().join("daemon");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };

    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| has_run_file(dir))
        .collect();
    dirs.sort();
    dirs
}

/// What a run directory says it holds, or its name when the marker is gone.
pub fn describe(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(MARKER))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().to_string())
}

/// A run file is a file the *daemon* left in its run directory.
///
/// Kargo's own files are not: a directory holding only those is one Kargo
/// prepared, or one a daemon has shut down and left.
pub(super) fn has_run_file(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .any(|entry| entry.path().is_file() && !entry.file_name().to_string_lossy().starts_with(OURS))
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity<'a>(kotlin: &'a str, jdk: &'a Path, jvm_args: &'a [String]) -> Identity<'a> {
        Identity {
            kotlin_version: kotlin,
            jdk_home: jdk,
            jvm_args,
        }
    }

    #[test]
    fn a_different_compiler_is_a_different_daemon() {
        let jdk = Path::new("/jdks/25");

        assert_ne!(
            identity("2.4.21", jdk, &[]).run_dir(),
            identity("2.5.0", jdk, &[]).run_dir(),
            "a daemon holds one compiler, so another version cannot reuse it"
        );
    }

    #[test]
    fn a_different_jdk_is_a_different_daemon() {
        assert_ne!(
            identity("2.4.21", Path::new("/jdks/21"), &[]).run_dir(),
            identity("2.4.21", Path::new("/jdks/25"), &[]).run_dir(),
            "the daemon is a JVM, and which JVM it is decides what it can target"
        );
    }

    #[test]
    fn different_jvm_arguments_are_a_different_daemon() {
        let heap = ["-Xmx4g".to_string()];

        assert_ne!(
            identity("2.4.21", Path::new("/jdks/25"), &[]).run_dir(),
            identity("2.4.21", Path::new("/jdks/25"), &heap).run_dir(),
            "a daemon already running with another heap is not the one this build asked for"
        );
    }

    #[test]
    fn the_same_identity_is_the_same_daemon() {
        let jdk = Path::new("/jdks/25");
        let heap = ["-Xmx4g".to_string()];

        assert_eq!(
            identity("2.4.21", jdk, &heap).run_dir(),
            identity("2.4.21", jdk, &heap).run_dir(),
            "a second build with the same answer to all three has to find the first's daemon, \
             or there is no reuse at all"
        );
    }

    #[test]
    fn an_identity_describes_itself_in_a_report() {
        let described = identity("2.4.21", Path::new("/jdks/25"), &["-Xmx4g".to_string()]).describe();

        assert!(
            described.contains("2.4.21"),
            "the version is the first thing asked: {described}"
        );
        assert!(described.contains("/jdks/25"), "and which JVM it runs on: {described}");
        assert!(
            described.contains("-Xmx4g"),
            "arguments that make it a separate daemon have to be visible in the report: {described}"
        );
    }

    #[test]
    fn an_identity_with_no_arguments_does_not_say_so() {
        let described = identity("2.4.21", Path::new("/jdks/25"), &[]).describe();

        assert!(
            !described.contains('('),
            "an empty parenthesis is noise in a report: {described}"
        );
    }

    #[test]
    fn an_empty_or_missing_run_directory_is_not_a_running_daemon() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            !has_run_file(&tmp.path().join("never-created")),
            "a daemon nothing has started has no run directory"
        );
        assert!(
            !has_run_file(tmp.path()),
            "an empty run directory is what a daemon leaves when it shuts down"
        );
    }

    #[test]
    fn the_marker_and_the_logs_are_not_evidence_of_a_daemon() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        mark(tmp.path(), "Kotlin 2.4.21, JDK at /jdks/25").expect("the temp dir is writable");
        std::fs::create_dir_all(tmp.path().join("logs")).expect("the temp dir is writable");

        assert!(
            !has_run_file(tmp.path()),
            "both are Kargo's own, and a directory it prepared must not read as a running daemon"
        );

        std::fs::write(tmp.path().join(INITIATOR), b"").expect("the temp dir is writable");
        std::fs::write(tmp.path().join(LOG), b"ready").expect("the temp dir is writable");

        assert!(
            !has_run_file(tmp.path()),
            "the initiator and the log are Kargo's too, and it writes both before the daemon \
             has started"
        );

        std::fs::write(tmp.path().join("kotlin-daemon.port"), b"34567").expect("the temp dir is writable");

        assert!(
            has_run_file(tmp.path()),
            "the file the daemon advertises itself with is the only signal there is"
        );
    }

    #[test]
    fn a_run_directory_is_described_by_its_marker() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        mark(tmp.path(), "Kotlin 2.4.21, JDK at /jdks/25").expect("the temp dir is writable");

        assert_eq!(
            describe(tmp.path()),
            "Kotlin 2.4.21, JDK at /jdks/25",
            "the key is a digest, so the marker is the only readable thing in there"
        );
    }

    #[test]
    fn a_run_directory_without_a_marker_falls_back_to_its_name() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let dir = tmp.path().join("deadbeefdeadbeef");
        std::fs::create_dir_all(&dir).expect("the temp dir is writable");

        assert_eq!(
            describe(&dir),
            "deadbeefdeadbeef",
            "a report naming an opaque key beats a report naming nothing"
        );
    }

    #[test]
    fn the_default_lifetime_outlasts_a_build_without_outlasting_the_day() {
        assert!(
            DEFAULT_IDLE >= Duration::from_secs(60),
            "a daemon that died between two builds of an edit loop would buy nothing"
        );
        assert!(
            DEFAULT_IDLE <= Duration::from_secs(60 * 60),
            "a one-off build must not leave a JVM holding memory for hours"
        );
    }
}
