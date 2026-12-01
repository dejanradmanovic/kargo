//! The diagnostics a successful compile produced, kept beside its fingerprint.
//!
//! A gated command runs no compiler, so it has nothing to print. Without this
//! the warnings a run reported survived exactly one invocation: the second
//! `kargo check` over an unchanged tree said `up-to-date` and nothing else,
//! and a reader who looked only at that had been told their code was clean
//! (kargo#209).
//!
//! Stored next to the fingerprint markers under
//! `.kargo/fingerprints/<target>/<profile>/`, written only after a compile the
//! compiler called successful, and read back only when the gate says that
//! compile still stands. The record is therefore exactly as current as the
//! `up-to-date` verdict itself -- if the verdict can be trusted, so can these.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fingerprint::{self, Fingerprint};
use crate::unit::Diagnostic;

/// The format version written into every record.
///
/// Read back strictly: a record from a different version is discarded rather
/// than interpreted, because a diagnostic shown wrong is worse than one not
/// shown at all -- it names a file and a line an editor will jump to.
const FORMAT: u32 = 1;

/// What one unit's last successful compile had to say.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    /// Always [`FORMAT`] when written.
    version: u32,
    /// The fingerprint of the compile that produced these.
    ///
    /// Checked on load, because the marker and the record can get out of step:
    /// a build-cache restore calls `mark_complete` without compiling, so a
    /// switched branch can leave the unit current at a fingerprint the record
    /// knows nothing about. Reprinting then would attach the old branch's
    /// warnings to the new branch's code.
    fingerprint: String,
    diagnostics: Vec<Diagnostic>,
}

fn record_path(fp_dir: &Path, unit_name: &str) -> PathBuf {
    fp_dir.join(format!("{unit_name}.diagnostics.json"))
}

/// Remember what this compile reported, replacing whatever the last one did.
///
/// An empty list is still written. "The last run found nothing" and "there is
/// no record" lead to the same output but not to the same next step: without
/// the file, a skip would have to assume the worst and say so.
pub fn save(fp_dir: &Path, unit_name: &str, fp: &Fingerprint, diagnostics: &[Diagnostic]) -> miette::Result<()> {
    let path = record_path(fp_dir, unit_name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(kargo_util::errors::KargoError::Io)?;
    }

    let record = Record {
        version: FORMAT,
        fingerprint: fp.hash.clone(),
        diagnostics: diagnostics.to_vec(),
    };
    let json = serde_json::to_string(&record).map_err(|e| kargo_util::errors::KargoError::Fs {
        message: format!("Failed to serialize diagnostics: {e}"),
    })?;

    std::fs::write(&path, json).map_err(|e| {
        kargo_util::errors::KargoError::Fs {
            message: format!("Failed to write diagnostics record: {e}"),
        }
        .into()
    })
}

/// What the last successful compile of this unit reported, if it still
/// describes the unit as it stands.
///
/// `None` when there is no record, when it cannot be read, when it was written
/// by a different format version, or when it belongs to a different
/// fingerprint than the one the unit is currently marked complete at. All of
/// those mean the same thing to a caller: nothing can honestly be reprinted,
/// so say nothing rather than guess.
///
/// The comparison is against the stored marker rather than a freshly computed
/// fingerprint, which costs one short file read instead of hashing every
/// source -- and the marker is the right thing to compare to, since the gate
/// has already found it current.
pub fn load(fp_dir: &Path, unit_name: &str) -> Option<Vec<Diagnostic>> {
    let content = std::fs::read_to_string(record_path(fp_dir, unit_name)).ok()?;
    let record: Record = serde_json::from_str(&content).ok()?;
    if record.version != FORMAT {
        return None;
    }

    let current = fingerprint::load(fp_dir, unit_name)?;
    (record.fingerprint == current.hash).then_some(record.diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::DiagnosticSeverity;

    fn warning(message: &str) -> Diagnostic {
        Diagnostic {
            severity: DiagnosticSeverity::Warning,
            message: message.to_string(),
            file: Some("src/Main.kt".to_string()),
            line: Some(12),
        }
    }

    fn fp(hash: &str) -> Fingerprint {
        Fingerprint { hash: hash.to_string() }
    }

    /// A record is only readable while the unit is marked complete at the same
    /// fingerprint, so every test here has to write the marker too.
    fn marked(dir: &Path, unit_name: &str, hash: &str) {
        fingerprint::save(dir, unit_name, &fp(hash)).expect("the dir is writable");
    }

    #[test]
    fn a_saved_record_reads_back_as_it_was_written() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "abc");

        save(
            tmp.path(),
            "main",
            &fp("abc"),
            &[warning("variable 'unused' is never used")],
        )
        .expect("the dir is writable");

        assert_eq!(
            load(tmp.path(), "main"),
            Some(vec![warning("variable 'unused' is never used")]),
            "the file and line are what an editor jumps to, so they have to survive the round trip"
        );
    }

    #[test]
    fn a_unit_with_no_record_loads_nothing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "abc");

        assert!(
            load(tmp.path(), "main").is_none(),
            "a project that has never been compiled has nothing to reprint"
        );
    }

    /// "The last run found nothing" is a different answer from "there is no
    /// record", and only the first one lets a skip stay silent honestly.
    #[test]
    fn a_clean_compile_records_an_empty_list_rather_than_no_file() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "abc");

        save(tmp.path(), "main", &fp("abc"), &[]).expect("the dir is writable");

        assert_eq!(
            load(tmp.path(), "main"),
            Some(Vec::new()),
            "a clean run has to be distinguishable from an unknown one"
        );
    }

    /// The case a build cache creates: `mark_complete` runs without a compile,
    /// so the unit is current at a fingerprint the record knows nothing about.
    /// Reprinting would attach the old branch's warnings to the new branch.
    #[test]
    fn a_record_from_another_fingerprint_is_discarded() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        save(tmp.path(), "main", &fp("from-the-old-branch"), &[warning("stale")]).expect("the dir is writable");
        marked(tmp.path(), "main", "restored-from-the-cache");

        assert!(
            load(tmp.path(), "main").is_none(),
            "a restore marks the unit current without producing diagnostics for it"
        );
    }

    #[test]
    fn a_record_with_no_marker_beside_it_is_discarded() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        save(tmp.path(), "main", &fp("abc"), &[warning("orphaned")]).expect("the dir is writable");

        assert!(
            load(tmp.path(), "main").is_none(),
            "nothing says the unit is current, so nothing says these still apply"
        );
    }

    #[test]
    fn a_record_from_another_format_version_is_discarded() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "abc");
        let future = format!(r#"{{"version":{},"fingerprint":"abc","diagnostics":[]}}"#, FORMAT + 1);
        std::fs::write(tmp.path().join("main.diagnostics.json"), future).expect("the dir is writable");

        assert!(
            load(tmp.path(), "main").is_none(),
            "a diagnostic shown wrong points an editor at the wrong line, which is worse than              showing none"
        );
    }

    #[test]
    fn a_record_that_is_not_json_is_discarded() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "abc");
        std::fs::write(tmp.path().join("main.diagnostics.json"), "truncated{").expect("the dir is writable");

        assert!(
            load(tmp.path(), "main").is_none(),
            "a half-written file is not a record"
        );
    }

    #[test]
    fn records_are_kept_apart_by_unit() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        marked(tmp.path(), "main", "a");
        marked(tmp.path(), "check", "b");

        save(tmp.path(), "main", &fp("a"), &[warning("from the build")]).expect("writable");
        save(tmp.path(), "check", &fp("b"), &[warning("from the check")]).expect("writable");

        assert_eq!(
            load(tmp.path(), "main").map(|d| d[0].message.clone()),
            Some("from the build".to_string())
        );
        assert_eq!(
            load(tmp.path(), "check").map(|d| d[0].message.clone()),
            Some("from the check".to_string()),
            "the build and the check are fingerprinted separately, so their records are too"
        );
    }
}
