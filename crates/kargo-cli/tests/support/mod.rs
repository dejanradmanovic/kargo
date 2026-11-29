//! Shared harness for the opt-in end-to-end tests.
//!
//! Both `e2e_*` targets drive the real `kargo` binary against the sample
//! projects in `tests/projects/`, so the copy-the-sample, run-the-binary and
//! skip-unless-opted-in machinery lives here instead of in each of them.
//!
//! Every target links its own copy of this module and uses a subset of it, so
//! the unused parts are not dead code in any meaningful sense.
#![allow(dead_code)]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

/// Whether the opt-in end-to-end tests should run.
pub fn enabled() -> bool {
    match std::env::var("KARGO_E2E") {
        Ok(value) => !value.is_empty() && value != "0",
        Err(_) => false,
    }
}

/// Return early from the calling test unless `KARGO_E2E` is set.
///
/// A target that wants this declares the module as `#[macro_use] mod support;`.
macro_rules! require_e2e {
    ($name:expr) => {
        if !$crate::support::enabled() {
            eprintln!("skipping {}: set KARGO_E2E=1 to run it", $name);
            return;
        }
    };
}

/// The `tests/projects/` directory at the repository root.
pub fn samples_dir() -> PathBuf {
    // crates/kargo-cli -> repository root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("projects")
}

/// Copy a sample project into a temporary directory, skipping build output.
///
/// The sample's `.kargo/` dependency cache comes along if it is there, so a
/// developer or a CI job that has fetched the samples once pays no download,
/// and the sample itself is never modified by a test.
pub fn copy_sample(name: &str) -> TempDir {
    let source = samples_dir().join(name);
    assert!(
        source.is_dir(),
        "sample project {name} is missing at {}",
        source.display()
    );

    let tmp = TempDir::new().expect("create temp dir");
    copy_tree(&source, tmp.path());
    tmp
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create destination directory");
    for entry in fs::read_dir(from).expect("read sample directory").flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == "build" {
            continue;
        }
        let target = to.join(&name);
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).expect("copy sample file");
        }
    }
}

#[allow(deprecated)]
pub fn kargo_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("kargo").expect("kargo binary");
    cmd.current_dir(dir);
    // Downloading a toolchain and a dozen processor JARs is slow, and a cold
    // cache on a slow link should not read as a failure.
    cmd.timeout(std::time::Duration::from_secs(900));
    cmd
}

/// What one `kargo` invocation produced.
pub struct Run {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

impl Run {
    /// Both streams, for assertions that do not care which one carried the
    /// text. Status lines go to stderr and the built program's own output to
    /// stdout, and a few assertions want either.
    pub fn combined(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Run `kargo <args>` in `dir` without asserting anything about the outcome.
pub fn kargo(dir: &Path, args: &[&str]) -> Run {
    let output = kargo_in(dir).args(args).output().expect("run kargo");
    Run {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        success: output.status.success(),
    }
}

/// Run `kargo <args>` in `dir` and require it to succeed.
pub fn kargo_ok(dir: &Path, args: &[&str]) -> Run {
    let run = kargo(dir, args);
    assert!(
        run.success,
        "kargo {} failed:\n{}",
        args.join(" "),
        run.combined()
    );
    run
}

/// Run `kargo <args>` in `dir` and require it to fail.
pub fn kargo_err(dir: &Path, args: &[&str]) -> Run {
    let run = kargo(dir, args);
    assert!(
        !run.success,
        "kargo {} should have failed:\n{}",
        args.join(" "),
        run.combined()
    );
    run
}

/// `build/jvm/<profile>` inside a project.
pub fn variant_dir(project: &Path, profile: &str) -> PathBuf {
    project.join("build").join("jvm").join(profile)
}

/// Where the dev build puts generated sources.
pub fn generated(project: &Path) -> PathBuf {
    variant_dir(project, "dev").join("generated")
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

pub fn write(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// Every file under `dir`, recursively. An unreadable directory yields nothing,
/// which lets a caller assert on "nothing was generated here" without first
/// checking that the directory exists.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// Entry names inside a jar, in archive order.
pub fn jar_entries(jar: &Path) -> Vec<String> {
    let archive = archive(jar);
    archive
        .file_names()
        .map(|name| {
            name.unwrap_or_else(|e| panic!("entry name in {}: {e}", jar.display()))
                .into_owned()
        })
        .collect()
}

/// The contents of one jar entry, as text.
pub fn jar_entry_text(jar: &Path, entry: &str) -> String {
    let mut archive = archive(jar);
    let mut file = archive
        .by_name(entry)
        .unwrap_or_else(|e| panic!("{entry} in {}: {e}", jar.display()));
    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .unwrap_or_else(|e| panic!("read {entry} from {}: {e}", jar.display()));
    contents
}

fn archive(jar: &Path) -> zip::ZipArchive<fs::File> {
    let file = fs::File::open(jar).unwrap_or_else(|e| panic!("open {}: {e}", jar.display()));
    zip::ZipArchive::new(file).unwrap_or_else(|e| panic!("read {} as a jar: {e}", jar.display()))
}

/// Read a lockfile with its line endings normalized.
///
/// Kargo writes `\n`, but `core.autocrlf=true` is the common Windows default
/// and rewrites the committed file to `\r\n` on checkout. Comparing raw bytes
/// would fail on every Windows developer's machine for a reason that has
/// nothing to do with the lockfile's contents.
pub fn lockfile_text(path: &Path) -> String {
    read(path).replace("\r\n", "\n")
}
