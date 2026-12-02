//! Incremental compilation support: change detection and partial recompilation.
//!
//! Two-tier strategy for deciding whether to recompile:
//! 1. **Mtime pre-check** — if no source file is newer than the stored mtime,
//!    the unit is definitely up-to-date without reading file contents.
//! 2. **Full fingerprint** — if mtime detects a potential change, compute the
//!    SHA-256 fingerprint and compare against the stored one.
//!
//! Fingerprint data lives in `.kargo/fingerprints/<target>/<profile>/` so it
//! does not pollute the `build/` output directory.

use std::path::{Path, PathBuf};

use crate::fingerprint::{self, Fingerprint};
use crate::unit::CompilationUnit;

/// Result of an incremental check.
#[derive(Debug)]
pub enum Decision {
    /// Inputs haven't changed; skip compilation.
    UpToDate,
    /// Inputs have changed; recompile. [`mark_complete`] saves what it carries
    /// once the compile succeeds.
    NeedsRebuild(Stale),
}

/// A unit that has to be built, and the markers to write once it has been.
///
/// The values are the ones the decision was reached from, carried rather than
/// recomputed: [`mark_complete`] would otherwise stat every source file and
/// hash the settings a second time, moments after the check did.
///
/// Carrying them is also the more conservative answer. A source file touched
/// *during* the compile is recorded as it was before it, so the next build
/// sees something newer than the marker and rebuilds; recomputing afterwards
/// would record the newer time and skip it.
#[derive(Debug)]
pub struct Stale {
    /// The fingerprint of the inputs as they were when this was decided.
    pub fingerprint: Fingerprint,
    /// The unit's sources, expanded once to reach this decision and handed on
    /// so the compiler does not walk the generated directories again.
    pub sources: Vec<PathBuf>,
    mtime: u64,
    source_count: usize,
    settings: String,
}

/// Check whether a compilation unit needs to be rebuilt.
///
/// `fp_dir` is the fingerprint storage directory
/// (typically `.kargo/fingerprints/<target>/<profile>/`).
///
/// Three tiers decide it, cheapest first. The stored mtime marker is read
/// before anything is computed, because its absence is the answer on a first
/// build and stating every source to discover that is a full pass over the
/// tree. If it is there, the unit's newest mtime, its source count and its
/// [`settings_hash`](crate::fingerprint::settings_hash) are compared against
/// it: the count catches a deleted file, which lowers no mtime, and the
/// settings catch what no source mtime can -- a Kotlin upgrade, edited
/// compiler arguments, or a change to the compiled output this unit sits on
/// top of. Only a unit that fails that comparison is hashed in full.
pub fn check(unit: &CompilationUnit, fp_dir: &Path, kotlin_version: &str) -> Decision {
    // An empty directory counts as a missing one: `BuildContext` re-creates it
    // after a clean, so its existence says nothing about what is in it.
    if !unit.output_dir.is_dir() || dir_is_empty(&unit.output_dir) {
        let sources = unit.all_sources();
        let markers = markers(unit, kotlin_version, &sources);
        let fingerprint = fingerprint::compute_over(unit, &sources, kotlin_version);
        return Decision::NeedsRebuild(markers.into_stale(fingerprint, sources));
    }

    compare(unit, fp_dir, kotlin_version)
}

/// Check whether a unit that leaves no artifact behind needs running again.
///
/// [`check`] starts by probing `output_dir`, which stands in for "has this
/// unit ever been built" and catches a `build/` someone deleted by hand. A
/// type-check writes nothing there -- `check_only` compiles into a temporary
/// directory it discards -- and `assemble_unit` hands it the *build's*
/// `classes_dir`, so that probe would answer for a neighbouring command: a
/// tree that had only ever been checked would look stale forever, and one a
/// build had populated would look current before its first check.
///
/// So the markers under `fp_dir` are the only evidence here, and their absence
/// is what makes the first run happen.
pub fn check_without_output(unit: &CompilationUnit, fp_dir: &Path, kotlin_version: &str) -> Decision {
    compare(unit, fp_dir, kotlin_version)
}

fn compare(unit: &CompilationUnit, fp_dir: &Path, kotlin_version: &str) -> Decision {
    let sources = unit.all_sources();

    if let Some((stored_mtime, stored_count)) = fingerprint::load_mtime(fp_dir, &unit.name) {
        let current = markers(unit, kotlin_version, &sources);
        let count_matches = stored_count == 0 || current.source_count == stored_count;
        let settings_match =
            fingerprint::load_settings(fp_dir, &unit.name).is_some_and(|stored| stored == current.settings);
        if current.mtime <= stored_mtime
            && count_matches
            && settings_match
            && fingerprint::load(fp_dir, &unit.name).is_some()
        {
            return Decision::UpToDate;
        }

        return slow_path(unit, fp_dir, kotlin_version, sources, current);
    }

    let current = markers(unit, kotlin_version, &sources);
    slow_path(unit, fp_dir, kotlin_version, sources, current)
}

fn slow_path(
    unit: &CompilationUnit,
    fp_dir: &Path,
    kotlin_version: &str,
    sources: Vec<PathBuf>,
    current: Markers,
) -> Decision {
    let fingerprint = fingerprint::compute_over(unit, &sources, kotlin_version);

    match fingerprint::load(fp_dir, &unit.name) {
        Some(stored) if stored == fingerprint => {
            // Touched but not modified: re-primed so the next build takes
            // the fast path.
            let _ = fingerprint::save_mtime(fp_dir, &unit.name, current.mtime, current.source_count);
            let _ = fingerprint::save_settings(fp_dir, &unit.name, &current.settings);
            Decision::UpToDate
        }
        _ => Decision::NeedsRebuild(current.into_stale(fingerprint, sources)),
    }
}

struct Markers {
    mtime: u64,
    source_count: usize,
    settings: String,
}

impl Markers {
    fn into_stale(self, fingerprint: Fingerprint, sources: Vec<PathBuf>) -> Stale {
        Stale {
            fingerprint,
            sources,
            mtime: self.mtime,
            source_count: self.source_count,
            settings: self.settings,
        }
    }
}

fn markers(unit: &CompilationUnit, kotlin_version: &str, sources: &[PathBuf]) -> Markers {
    Markers {
        mtime: fingerprint::max_mtime_of(sources),
        source_count: unit.sources.len(),
        settings: fingerprint::settings_hash(unit, kotlin_version),
    }
}

/// Save the fingerprint, mtime, and settings markers after a successful
/// compilation.
///
/// # Errors
///
/// `KargoError::Io` or `KargoError::Fs` if a marker cannot be written, which
/// leaves the unit reading as stale rather than wrongly up-to-date.
pub fn mark_complete(fp_dir: &Path, unit_name: &str, stale: &Stale) -> miette::Result<()> {
    fingerprint::save(fp_dir, unit_name, &stale.fingerprint)?;
    fingerprint::save_mtime(fp_dir, unit_name, stale.mtime, stale.source_count)?;
    fingerprint::save_settings(fp_dir, unit_name, &stale.settings)?;
    Ok(())
}

fn dir_is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut rd| rd.next().is_none()).unwrap_or(true)
}
