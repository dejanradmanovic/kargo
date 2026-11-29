mod support;

use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, IncrementalDecision};
use support::{write, BuiltUnit};

/// Name the decision, so a failure says which branch was taken.
fn describe(decision: &IncrementalDecision) -> &'static str {
    match decision {
        IncrementalDecision::UpToDate => "UpToDate",
        IncrementalDecision::NeedsRebuild(_) => "NeedsRebuild",
    }
}

fn check(built: &BuiltUnit) -> IncrementalDecision {
    incremental::check(&built.unit, &built.fp_dir, "2.3.0")
}

/// Rewind the stored mtime so the fast path fails and `check` falls through to
/// the content fingerprint.
fn rewind_mtime(built: &BuiltUnit) {
    fingerprint::save_mtime(&built.fp_dir, &built.unit.name, 1, built.unit.sources.len())
        .expect("the marker is writable");
}

/// Run the check, then record the result the way a successful build would.
fn build_once(built: &BuiltUnit) {
    match check(built) {
        IncrementalDecision::NeedsRebuild(fp) => {
            incremental::mark_complete(&built.fp_dir, &built.unit.name, &fp, &built.unit)
                .expect("recording a completed build succeeds");
        }
        IncrementalDecision::UpToDate => panic!("expected a rebuild on the first check"),
    }
}

// -- first build -----------------------------------------------------------

#[test]
fn a_unit_with_no_output_directory_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    built.unit.output_dir = built.project.join("build").join("never-built");

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "there is no output to reuse"
    );
}

#[test]
fn a_unit_with_an_empty_output_directory_needs_a_rebuild() {
    let built = BuiltUnit::new();
    std::fs::remove_file(built.unit.output_dir.join("MainKt.class"))
        .expect("the fixture wrote a class file");
    build_once(&built);

    // `BuildContext` re-creates the output directory before every build, so
    // after a `kargo clean` the directory exists but holds nothing. Trusting
    // the marker there would skip a build that has no output at all.
    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "an empty output directory cannot be up-to-date even with a stored marker"
    );
}

#[test]
fn a_first_build_needs_a_rebuild_even_with_output_present() {
    let built = BuiltUnit::new();

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "output with no stored fingerprint cannot be shown to be current"
    );
}

// -- the up-to-date path ---------------------------------------------------

#[test]
fn an_unchanged_unit_is_up_to_date_after_being_marked_complete() {
    let built = BuiltUnit::new();
    build_once(&built);

    let decision = check(&built);

    assert!(
        matches!(decision, IncrementalDecision::UpToDate),
        "nothing changed, so the compiler must not run again — got {}",
        describe(&decision)
    );
}

#[test]
fn a_stored_mtime_without_a_stored_fingerprint_still_rebuilds() {
    let built = BuiltUnit::new();
    build_once(&built);
    std::fs::remove_file(fingerprint::fingerprint_path(&built.fp_dir, "main"))
        .expect("the fingerprint was written");

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "the fast path requires both markers; half a record proves nothing"
    );
}

// -- change detection ------------------------------------------------------

#[test]
fn an_edited_source_needs_a_rebuild() {
    let built = BuiltUnit::new();
    build_once(&built);

    write(&built.source, "fun main() { println(1) }");

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "an edit has to recompile"
    );
}

#[test]
fn a_touched_but_unmodified_source_is_up_to_date() {
    let built = BuiltUnit::new();
    build_once(&built);
    // Rewind the stored mtime so the fast path fails and the content
    // fingerprint is what decides.
    fingerprint::save_mtime(&built.fp_dir, "main", 1, built.unit.sources.len())
        .expect("the marker is writable");

    let decision = check(&built);

    assert!(
        matches!(decision, IncrementalDecision::UpToDate),
        "identical content must not recompile just because the mtime moved — got {}",
        describe(&decision)
    );
    let (restored, _) = fingerprint::load_mtime(&built.fp_dir, "main")
        .expect("the marker is still there after the check");
    assert!(
        restored > 1,
        "the fast path is re-primed, so the next build skips the hashing too"
    );
}

#[test]
fn a_removed_source_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    let second = built.project.join("src").join("Extra.kt");
    write(&second, "class Extra");
    built.unit.sources.push(second.clone());
    build_once(&built);

    // Deleting a file does not raise the maximum mtime, so only the source
    // count catches this.
    built.unit.sources.retain(|p| p != &second);

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "a deleted source changes the output, so it has to recompile"
    );
}

#[test]
fn an_added_source_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    build_once(&built);

    let second = built.project.join("src").join("Extra.kt");
    write(&second, "class Extra");
    built.unit.sources.push(second);

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "a new source has to be compiled"
    );
}

#[test]
fn a_changed_compiler_arg_rebuilds_once_the_fingerprint_is_consulted() {
    let mut built = BuiltUnit::new();
    build_once(&built);
    built.unit.compiler_args.push("-Werror".into());
    // Force the slow path, which is where `compiler_args` is actually compared.
    rewind_mtime(&built);

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "a profile change alters the output, so the fingerprint has to differ"
    );
}

#[test]
fn a_kotlin_upgrade_rebuilds_once_the_fingerprint_is_consulted() {
    let built = BuiltUnit::new();
    build_once(&built);
    rewind_mtime(&built);

    let decision = incremental::check(&built.unit, &built.fp_dir, "2.4.0");

    assert!(
        matches!(decision, IncrementalDecision::NeedsRebuild(_)),
        "a different compiler produces different bytecode"
    );
}

// The two cases below pin down a gap in the mtime fast path rather than
// behaviour worth keeping. `compiler_args` and the Kotlin version are both
// hashed into the fingerprint, but `check` returns `UpToDate` from the mtime
// comparison before the fingerprint is ever computed — and neither Kargo.toml
// nor the toolchain is part of `max_mtime`, which only looks at sources. So
// editing `[profile.*] compiler-args` or bumping `package.kotlin` leaves the
// build reporting up-to-date over bytecode from the old settings.
//
// They are written as the code behaves so the suite stays green and the hole
// stays visible. Flip the assertion when the fast path learns to notice.

#[test]
fn a_changed_compiler_arg_is_missed_while_the_mtime_fast_path_holds() {
    let mut built = BuiltUnit::new();
    build_once(&built);

    built.unit.compiler_args.push("-Werror".into());

    assert!(
        matches!(check(&built), IncrementalDecision::UpToDate),
        "known gap: the fast path short-circuits before compiler_args is compared"
    );
}

#[test]
fn a_kotlin_upgrade_is_missed_while_the_mtime_fast_path_holds() {
    let built = BuiltUnit::new();
    build_once(&built);

    assert!(
        matches!(
            incremental::check(&built.unit, &built.fp_dir, "2.4.0"),
            IncrementalDecision::UpToDate
        ),
        "known gap: the fast path short-circuits before the Kotlin version is compared"
    );
}

#[test]
fn a_legacy_marker_without_a_count_still_allows_a_skip() {
    let built = BuiltUnit::new();
    build_once(&built);
    // An older Kargo stored only the timestamp. A stored count of 0 means
    // "unknown" and must not be read as "zero sources", which would rebuild
    // every project once after an upgrade.
    let (mtime, _) = fingerprint::load_mtime(&built.fp_dir, "main").expect("written by build_once");
    write(&built.fp_dir.join("main.mtime"), &mtime.to_string());

    assert!(
        matches!(check(&built), IncrementalDecision::UpToDate),
        "an upgrade must not force a rebuild of an otherwise current project"
    );
}

// -- mark_complete ---------------------------------------------------------

#[test]
fn mark_complete_writes_both_markers() {
    let built = BuiltUnit::new();
    let fp = fingerprint::compute(&built.unit, "2.3.0");

    incremental::mark_complete(&built.fp_dir, "main", &fp, &built.unit)
        .expect("recording a build succeeds");

    assert_eq!(
        fingerprint::load(&built.fp_dir, "main"),
        Some(fp),
        "the fingerprint has to be stored for the slow path"
    );
    let (_, count) = fingerprint::load_mtime(&built.fp_dir, "main")
        .expect("the mtime marker has to be stored for the fast path");
    assert_eq!(count, 1, "the source count is recorded alongside the mtime");
}

#[test]
fn mark_complete_keeps_units_independent() {
    let built = BuiltUnit::new();
    let mut test_unit = built.unit.clone();
    test_unit.name = "test".into();

    let main_fp = fingerprint::compute(&built.unit, "2.3.0");
    incremental::mark_complete(&built.fp_dir, "main", &main_fp, &built.unit).expect("writable");

    assert!(
        fingerprint::load(&built.fp_dir, "test").is_none(),
        "marking main complete must not make test look built"
    );
    assert!(
        matches!(
            incremental::check(&test_unit, &built.fp_dir, "2.3.0"),
            IncrementalDecision::NeedsRebuild(_)
        ),
        "the test unit has never been compiled"
    );
}
