//! Watch command: rebuild (and optionally run) on file changes.
//!
//! By default, `kargo watch` builds and runs the project on every change.
//! Pass `--build-only` to only build without running.
//!
//! Uses `notify` to watch source directories, `Kargo.toml`, and resource
//! directories. Events are debounced so rapid saves (e.g. from an IDE)
//! trigger a single cycle.

use std::path::{Path, PathBuf};
use std::time::Duration;

use miette::Result;
use notify::{RecursiveMode, Watcher};
use tokio::sync::mpsc::UnboundedReceiver as Receiver;

use kargo_core::manifest::Manifest;
use kargo_ops::ops_build::{self, BuildOptions};
use kargo_ops::ops_run::Program;
use kargo_util::errors::KargoError;
use kargo_util::ui;

const DEBOUNCE_MS: u64 = 300;

pub async fn exec(build_only: bool, verbose: bool) -> Result<()> {
    let cwd = std::env::current_dir().map_err(KargoError::Io)?;
    let mode = if build_only { "build" } else { "build + run" };

    let watch_paths = collect_watch_paths(&cwd)?;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            if is_relevant_event(&event) {
                let _ = tx.send(());
            }
        }
    })
    .map_err(|e| KargoError::Fs {
        message: format!("Failed to create a file watcher: {e}"),
    })?;

    for path in &watch_paths {
        if path.is_dir() {
            watcher
                .watch(path, RecursiveMode::Recursive)
                .map_err(|e| KargoError::Fs {
                    message: format!("Failed to watch {}: {e}", path.display()),
                })?;
        } else if path.is_file() {
            watcher
                .watch(path, RecursiveMode::NonRecursive)
                .map_err(|e| KargoError::Fs {
                    message: format!("Failed to watch {}: {e}", path.display()),
                })?;
        }
    }

    ui::status("Watching", &format!("for changes (mode: {mode})"));
    if verbose {
        for p in &watch_paths {
            ui::detail(&format!("watching: {}", p.display()));
        }
    }

    let mut program = run_cycle(&cwd, build_only, verbose).await;

    while next_change(&mut rx, &mut program).await {
        // Debounce: drain additional events within the window
        tokio::time::sleep(Duration::from_millis(DEBOUNCE_MS)).await;
        while rx.try_recv().is_ok() {}

        // Before the clear, so the line survives in a redirected log and marks
        // where the previous program's output ends.
        stop(program.take()).await;

        // Deferred, so the cycle that is being replaced stays on screen until
        // there is a line to replace it with, and a redirected stream keeps its
        // history instead of taking an escape sequence.
        ui::clear_before_next_line();
        ui::status("Detected", &format!("change at {}, rebuilding...", local_time()));
        program = run_cycle(&cwd, build_only, verbose).await;
    }

    Ok(())
}

/// Wait for the next file change, reporting the program's exit the moment it
/// happens. False once the watcher is gone and no further change can arrive.
///
/// Racing the two is what makes a crash visible. Waiting on the channel alone
/// would leave a program that died looking exactly like one still serving,
/// until some later save happened to reveal it — and the save is the one
/// moment the user is thinking about their edit rather than about the program.
async fn next_change(rx: &mut Receiver<()>, program: &mut Option<Program>) -> bool {
    loop {
        let Some(running) = program.as_mut() else {
            return rx.recv().await.is_some();
        };

        tokio::select! {
            change = rx.recv() => return change.is_some(),
            () = running.exited() => {
                // The program is gone, so there is nothing to stop next cycle,
                // and the session continues: the fix is the next change.
                *program = None;
                ui::status("Watching", "for changes...");
            }
        }
    }
}

/// The local time, to the second.
///
/// Every cycle is stamped with it: a watch session clears the screen on each
/// change, so without the time there is nothing to say whether the build on
/// screen is the one the last save triggered or the one before it.
fn local_time() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// Build, then start the program and hand it back still running.
///
/// The program is not awaited: a server never exits, and waiting for one here
/// left the watcher dead to every change that followed (kargo#187). The
/// "Watching" line comes before the program starts so that the program's own
/// output is the last thing on screen, where a developer looks for it.
async fn run_cycle(cwd: &Path, build_only: bool, verbose: bool) -> Option<Program> {
    let built = build(cwd, verbose).await;
    ui::status("Watching", "for changes...");

    if !built || build_only {
        return None;
    }
    start(cwd, verbose).await
}

/// Build the project, reporting a failure instead of propagating it: a watch
/// session has to outlive a broken build, since fixing it is the next change.
async fn build(cwd: &Path, verbose: bool) -> bool {
    let options = BuildOptions {
        verbose,
        ..Default::default()
    };

    match ops_build::build(cwd, &options).await {
        Ok(result) => result.success,
        Err(e) => {
            ui::status_warn("Error", &format!("{e}"));
            false
        }
    }
}

/// Start the program, reporting a failure the same way.
async fn start(cwd: &Path, verbose: bool) -> Option<Program> {
    match kargo_ops::ops_run::start(cwd, None, &[], verbose).await {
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

/// Collect all paths that should be watched for changes.
fn collect_watch_paths(project_dir: &Path) -> Result<Vec<PathBuf>> {
    let manifest = Manifest::from_path(&project_dir.join("Kargo.toml"))?;
    let discovered = kargo_ops::discover_sources(project_dir, &manifest);

    let mut paths = Vec::new();

    for ss in discovered.main_sources.iter().chain(discovered.test_sources.iter()) {
        for dir in &ss.kotlin_dirs {
            if dir.is_dir() {
                paths.push(dir.clone());
            }
        }
        for dir in &ss.resource_dirs {
            if dir.is_dir() {
                paths.push(dir.clone());
            }
        }
    }

    let manifest_path = project_dir.join("Kargo.toml");
    if manifest_path.is_file() {
        paths.push(manifest_path);
    }

    paths.sort();
    paths.dedup();

    let mut pruned = Vec::new();
    for path in &paths {
        let is_child = pruned
            .iter()
            .any(|parent: &PathBuf| path.starts_with(parent) && path != parent);
        if !is_child {
            pruned.push(path.clone());
        }
    }

    Ok(pruned)
}

/// Filter out events that are unlikely to be meaningful source changes.
fn is_relevant_event(event: &notify::Event) -> bool {
    use notify::EventKind;

    match event.kind {
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) => {}
        _ => return false,
    }

    event.paths.iter().any(|p| {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");

        if name.starts_with('.') || name.ends_with('~') || name.ends_with(".swp") {
            return false;
        }
        if p.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s == "build" || s == ".kargo" || s == "target"
        }) {
            return false;
        }

        matches!(
            ext,
            "kt" | "java" | "toml" | "properties" | "xml" | "json" | "yaml" | "yml"
        ) || name == "Kargo.toml"
    })
}

// `collect_watch_paths` and `is_relevant_event` are private, and they decide
// what a `kargo watch` session reacts to, so the tests live here.
#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind};
    use notify::{Event, EventKind};

    fn event(kind: EventKind, paths: &[&str]) -> Event {
        Event {
            kind,
            paths: paths.iter().map(PathBuf::from).collect(),
            ..Event::default()
        }
    }

    fn modified(paths: &[&str]) -> Event {
        event(EventKind::Modify(ModifyKind::Any), paths)
    }

    /// A single-JVM-target project in the `src/main/kotlin` layout, with the
    /// directories actually created, since the collector only keeps paths that
    /// exist on disk.
    fn jvm_project() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::fs::write(
            tmp.path().join("Kargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n[targets.jvm]\njava-target = \"21\"\n",
        )
        .expect("the temp file is writable");
        for dir in ["src/main/kotlin", "src/main/resources", "src/test/kotlin"] {
            std::fs::create_dir_all(tmp.path().join(dir)).expect("the temp dir is writable");
        }
        tmp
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

    #[test]
    fn a_modified_kotlin_source_is_relevant() {
        assert!(is_relevant_event(&modified(&["src/main/kotlin/Main.kt"])));
    }

    #[test]
    fn creates_and_removes_are_relevant_too() {
        assert!(is_relevant_event(&event(
            EventKind::Create(CreateKind::File),
            &["src/main/kotlin/New.kt"]
        )));
        assert!(is_relevant_event(&event(
            EventKind::Remove(RemoveKind::File),
            &["src/main/kotlin/Gone.kt"]
        )));
    }

    #[test]
    fn an_access_event_is_ignored() {
        assert!(
            !is_relevant_event(&event(EventKind::Access(AccessKind::Any), &["src/main/kotlin/Main.kt"])),
            "reading a file is not a change, and editors read constantly"
        );
    }

    #[test]
    fn every_source_extension_the_project_compiles_is_relevant() {
        for ext in ["kt", "java", "toml", "properties", "xml", "json", "yaml", "yml"] {
            let path = format!("src/main/kotlin/File.{ext}");
            assert!(
                is_relevant_event(&modified(&[&path])),
                "`.{ext}` affects the build, so a change to it should rebuild"
            );
        }
    }

    #[test]
    fn an_unrelated_extension_is_ignored() {
        assert!(!is_relevant_event(&modified(&["docs/guide.md"])));
        assert!(!is_relevant_event(&modified(&["assets/logo.png"])));
    }

    #[test]
    fn kargo_toml_is_relevant_even_though_it_is_matched_by_name() {
        assert!(
            is_relevant_event(&modified(&["Kargo.toml"])),
            "the manifest drives the whole build"
        );
    }

    #[test]
    fn editor_scratch_files_are_ignored() {
        assert!(
            !is_relevant_event(&modified(&["src/main/kotlin/.Main.kt.swp"])),
            "a dotfile is an editor's business, not a source change"
        );
        assert!(
            !is_relevant_event(&modified(&["src/main/kotlin/Main.kt~"])),
            "a tilde file is a backup"
        );
        assert!(
            !is_relevant_event(&modified(&["src/main/kotlin/Main.kt.swp"])),
            "a .swp file is vim's lock, written on every keystroke"
        );
    }

    #[test]
    fn output_directories_are_ignored() {
        for path in [
            "build/classes/Main.class.kt",
            "target/debug/thing.kt",
            ".kargo/dependencies/lib.xml",
        ] {
            assert!(
                !is_relevant_event(&modified(&[path])),
                "{path} is output, and reacting to it would rebuild forever"
            );
        }
    }

    #[test]
    fn a_nested_output_directory_is_still_ignored() {
        assert!(
            !is_relevant_event(&modified(&["src/main/kotlin/build/Generated.kt"])),
            "the check is on any path component, not just the first"
        );
    }

    #[test]
    fn an_event_with_no_paths_is_ignored() {
        assert!(!is_relevant_event(&modified(&[])));
    }

    #[test]
    fn one_relevant_path_among_several_is_enough() {
        assert!(
            is_relevant_event(&modified(&["docs/guide.md", "src/main/kotlin/Main.kt"])),
            "a rename reports both paths, and only one of them has to matter"
        );
    }

    #[test]
    fn the_manifest_and_the_source_directories_are_watched() {
        let tmp = jvm_project();
        let paths = collect_watch_paths(tmp.path()).expect("the project is valid");

        assert!(
            paths.contains(&tmp.path().join("Kargo.toml")),
            "a manifest change has to retrigger discovery: {paths:?}"
        );
        assert!(
            paths.iter().any(|p| p.ends_with("main/kotlin")),
            "the main sources are the point of watching: {paths:?}"
        );
        assert!(
            paths.iter().any(|p| p.ends_with("main/resources")),
            "resources are packaged into the artifact: {paths:?}"
        );
    }

    #[test]
    fn test_sources_are_watched_as_well() {
        let tmp = jvm_project();
        let paths = collect_watch_paths(tmp.path()).expect("the project is valid");

        assert!(
            paths.iter().any(|p| p.ends_with("test/kotlin")),
            "`kargo watch` runs the build, which compiles tests too: {paths:?}"
        );
    }

    #[test]
    fn directories_that_do_not_exist_are_not_watched() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        std::fs::write(
            tmp.path().join("Kargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n\n[targets.jvm]\n",
        )
        .expect("the temp file is writable");

        let paths = collect_watch_paths(tmp.path()).expect("a project with no sources yet is valid");

        assert_eq!(
            paths,
            vec![tmp.path().join("Kargo.toml")],
            "watching a path that does not exist fails the watcher, so only \
             existing directories are collected"
        );
    }

    #[test]
    fn the_collected_paths_are_sorted_and_deduplicated() {
        let tmp = jvm_project();
        let paths = collect_watch_paths(tmp.path()).expect("the project is valid");

        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted, "the list is sorted before pruning: {paths:?}");

        let mut deduped = paths.clone();
        deduped.dedup();
        assert_eq!(paths, deduped, "a directory is watched once: {paths:?}");
    }

    #[test]
    fn a_directory_inside_another_watched_one_is_pruned() {
        let tmp = jvm_project();
        // `notify` watches recursively, so watching both a parent and its child
        // delivers every event twice.
        let paths = collect_watch_paths(tmp.path()).expect("the project is valid");

        for (i, parent) in paths.iter().enumerate() {
            for child in paths.iter().skip(i + 1) {
                assert!(
                    !child.starts_with(parent),
                    "{} is inside {}, so it is already covered recursively",
                    child.display(),
                    parent.display()
                );
            }
        }
    }

    #[test]
    fn a_project_without_a_manifest_is_an_error() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            collect_watch_paths(tmp.path()).is_err(),
            "there is nothing to watch and nothing to build"
        );
    }
}
