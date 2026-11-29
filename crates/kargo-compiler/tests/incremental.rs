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
            incremental::mark_complete(&built.fp_dir, &built.unit.name, &fp, &built.unit, "2.3.0")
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

// Neither Kargo.toml nor the toolchain is covered by `max_mtime`, so a change
// to either leaves every source mtime where it was. Each setting is checked
// twice below: once with the mtime fast path intact, which is the case that
// used to be missed, and once through the content fingerprint.

#[test]
fn a_changed_compiler_arg_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    build_once(&built);

    built.unit.compiler_args.push("-Werror".into());

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "editing `[profile.*] compiler-args` changes the output, and it touches \
         no source file, so only the settings hash can catch it"
    );
}

#[test]
fn a_changed_compiler_arg_needs_a_rebuild_on_the_slow_path_too() {
    let mut built = BuiltUnit::new();
    build_once(&built);
    built.unit.compiler_args.push("-Werror".into());
    rewind_mtime(&built);

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "compiler args are in the fingerprint as well as the settings hash"
    );
}

#[test]
fn a_kotlin_upgrade_needs_a_rebuild() {
    let built = BuiltUnit::new();
    build_once(&built);

    assert!(
        matches!(
            incremental::check(&built.unit, &built.fp_dir, "2.4.0"),
            IncrementalDecision::NeedsRebuild(_)
        ),
        "a different compiler produces different bytecode, however old the sources are"
    );
}

#[test]
fn a_kotlin_upgrade_needs_a_rebuild_on_the_slow_path_too() {
    let built = BuiltUnit::new();
    build_once(&built);
    rewind_mtime(&built);

    assert!(
        matches!(
            incremental::check(&built.unit, &built.fp_dir, "2.4.0"),
            IncrementalDecision::NeedsRebuild(_)
        ),
        "the Kotlin version is in the fingerprint as well as the settings hash"
    );
}

#[test]
fn a_changed_classpath_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    build_once(&built);

    built
        .unit
        .classpath
        .push(std::path::PathBuf::from("/deps/new-lib.jar"));

    assert!(
        matches!(check(&built), IncrementalDecision::NeedsRebuild(_)),
        "a dependency added to the classpath can change what the sources resolve to"
    );
}

#[test]
fn a_unit_built_before_the_settings_marker_existed_is_not_rebuilt_twice() {
    let built = BuiltUnit::new();
    build_once(&built);
    // An older Kargo wrote no settings marker. The first check then has to fall
    // through to the fingerprint, find the content unchanged, and write the
    // marker so the next check takes the fast path again.
    std::fs::remove_file(built.fp_dir.join("main.settings"))
        .expect("mark_complete wrote the settings marker");

    assert!(
        matches!(check(&built), IncrementalDecision::UpToDate),
        "an upgrade must not force a rebuild of an otherwise current project"
    );
    assert!(
        built.fp_dir.join("main.settings").is_file(),
        "the marker is written on the way through, so the skip is cheap next time"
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

    incremental::mark_complete(&built.fp_dir, "main", &fp, &built.unit, "2.3.0")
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
    incremental::mark_complete(&built.fp_dir, "main", &main_fp, &built.unit, "2.3.0")
        .expect("writable");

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
