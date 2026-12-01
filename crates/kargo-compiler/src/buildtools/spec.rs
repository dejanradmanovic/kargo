//! The spec file the shim reads.
//!
//! One `key=value` per line, keys repeating to make a list. A file rather than
//! arguments for the reason [`argfile`](crate::argfile) exists: the source
//! list of any real project is past the Windows command-line limit.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

/// What one compilation tells the shim.
pub struct Spec<'a> {
    /// The jars the API's implementation is loaded from.
    pub implementation: &'a [PathBuf],
    /// Every source file in the unit. The backend decides which of them a
    /// change actually reached, so this is the whole list every build.
    pub sources: &'a [PathBuf],
    /// Where classes go.
    pub output_dir: &'a Path,
    /// The incremental state directory, already prepared.
    pub work_dir: &'a Path,
    /// The project root, which the backend records paths relative to.
    pub project_dir: &'a Path,
    /// This target and profile's output root.
    pub build_dir: &'a Path,
    /// The compiler arguments, in `kotlinc` spelling.
    pub args: &'a [String],
}

impl Spec<'_> {
    /// Write the spec to `path` and return it.
    pub fn write(&self, path: &Path) -> miette::Result<PathBuf> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(KargoError::Io)?;
        }
        std::fs::write(path, self.render()).map_err(KargoError::Io)?;
        Ok(path.to_path_buf())
    }

    fn render(&self) -> String {
        let mut out = String::new();
        for jar in self.implementation {
            append(&mut out, "impl", &jar.to_string_lossy());
        }
        for source in self.sources {
            append(&mut out, "source", &source.to_string_lossy());
        }
        append(&mut out, "out", &self.output_dir.to_string_lossy());
        append(&mut out, "work", &self.work_dir.to_string_lossy());
        append(&mut out, "root", &self.project_dir.to_string_lossy());
        append(&mut out, "module-build", &self.build_dir.to_string_lossy());
        for arg in self.args {
            append(&mut out, "arg", arg);
        }
        out
    }
}

/// Append one entry, dropping a value that would not survive the round trip.
///
/// A value with a newline in it would read back as two entries, so a path
/// containing one is left out rather than silently corrupting the spec. No
/// path Kargo builds has one; a source file named by hand could.
fn append(out: &mut String, key: &str, value: &str) {
    if value.contains('\n') || value.contains('\r') {
        tracing::warn!("dropping `{key}` from the build-tools spec: its value spans lines");
        return;
    }
    let _ = writeln!(out, "{key}={value}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec<'a>(sources: &'a [PathBuf], args: &'a [String]) -> Spec<'a> {
        Spec {
            implementation: &[],
            sources,
            output_dir: Path::new("/p/build/classes"),
            work_dir: Path::new("/p/.kargo/incremental"),
            project_dir: Path::new("/p"),
            build_dir: Path::new("/p/build"),
            args,
        }
    }

    #[test]
    fn every_source_gets_its_own_entry() {
        let sources = vec![PathBuf::from("/p/A.kt"), PathBuf::from("/p/B.kt")];

        let rendered = spec(&sources, &[]).render();

        assert_eq!(
            rendered.lines().filter(|l| l.starts_with("source=")).count(),
            2,
            "the shim reads one source per line, so a joined list would be one unreadable path"
        );
    }

    #[test]
    fn an_argument_keeps_its_own_spelling() {
        let args = vec!["-Xjsr305=strict".to_string()];

        let rendered = spec(&[], &args).render();

        assert!(
            rendered.contains("arg=-Xjsr305=strict"),
            "only the first `=` separates the key, so a value may hold more: {rendered}"
        );
    }

    #[test]
    fn a_value_spanning_lines_is_dropped_rather_than_split() {
        let sources = vec![PathBuf::from("/p/ok.kt"), PathBuf::from("/p/two\nlines.kt")];

        let rendered = spec(&sources, &[]).render();

        assert_eq!(
            rendered.lines().filter(|l| l.starts_with("source=")).count(),
            1,
            "a second line would read back as an entry of its own: {rendered}"
        );
    }

    #[test]
    fn the_directories_are_each_named_once() {
        let rendered = spec(&[], &[]).render();

        for key in ["out", "work", "root", "module-build"] {
            assert_eq!(
                rendered.lines().filter(|l| l.starts_with(&format!("{key}="))).count(),
                1,
                "the shim reads the first `{key}`, so a second would be ignored silently: {rendered}"
            );
        }
    }

    #[test]
    fn writing_the_spec_creates_its_directory() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let path = tmp.path().join("nested").join("spec.txt");

        let written = spec(&[], &[]).write(&path).expect("the temp dir is writable");

        assert!(
            written.is_file(),
            "the shim is handed this path, so writing it cannot be conditional on the directory"
        );
    }
}
