//! The incremental rebuild decision: which edits invalidate a unit and which leave it up to
//! date.

mod support;

use kargo_compiler::fingerprint;
use kargo_compiler::incremental::{self, Decision};
use support::{write, BuiltUnit};

/// Name the decision, so a failure says which branch was taken.
fn describe(decision: &Decision) -> &'static str {
    match decision {
        Decision::UpToDate => "UpToDate",
        Decision::NeedsRebuild(_) => "NeedsRebuild",
    }
}

fn check(built: &BuiltUnit) -> Decision {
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
        Decision::NeedsRebuild(stale) => {
            incremental::mark_complete(&built.fp_dir, &built.unit.name, &stale)
                .expect("recording a completed build succeeds");
        }
        Decision::UpToDate => panic!("expected a rebuild on the first check"),
    }
}

#[test]
fn a_unit_with_no_output_directory_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    built.unit.output_dir = built.project.join("build").join("never-built");

    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "there is no output to reuse"
    );
}

#[test]
fn a_unit_with_an_empty_output_directory_needs_a_rebuild() {
    let built = BuiltUnit::new();
    std::fs::remove_file(built.unit.output_dir.join("MainKt.class")).expect("the fixture wrote a class file");
    build_once(&built);

    // `BuildContext` re-creates the output directory before every build, so
    // after a `kargo clean` the directory exists but holds nothing. Trusting
    // the marker there would skip a build that has no output at all.
    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "an empty output directory cannot be up-to-date even with a stored marker"
    );
}

#[test]
fn a_first_build_needs_a_rebuild_even_with_output_present() {
    let built = BuiltUnit::new();

    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "output with no stored fingerprint cannot be shown to be current"
    );
}

#[test]
fn an_unchanged_unit_is_up_to_date_after_being_marked_complete() {
    let built = BuiltUnit::new();
    build_once(&built);

    let decision = check(&built);

    assert!(
        matches!(decision, Decision::UpToDate),
        "nothing changed, so the compiler must not run again — got {}",
        describe(&decision)
    );
}

#[test]
fn a_stored_mtime_without_a_stored_fingerprint_still_rebuilds() {
    let built = BuiltUnit::new();
    build_once(&built);
    std::fs::remove_file(fingerprint::path(&built.fp_dir, "main")).expect("the fingerprint was written");

    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "the fast path requires both markers; half a record proves nothing"
    );
}

#[test]
fn an_edited_source_needs_a_rebuild() {
    let built = BuiltUnit::new();
    build_once(&built);

    write(&built.source, "fun main() { println(1) }");

    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "an edit has to recompile"
    );
}

#[test]
fn a_touched_but_unmodified_source_is_up_to_date() {
    let built = BuiltUnit::new();
    build_once(&built);
    // Rewind the stored mtime so the fast path fails and the content
    // fingerprint is what decides.
    fingerprint::save_mtime(&built.fp_dir, "main", 1, built.unit.sources.len()).expect("the marker is writable");

    let decision = check(&built);

    assert!(
        matches!(decision, Decision::UpToDate),
        "identical content must not recompile just because the mtime moved — got {}",
        describe(&decision)
    );
    let (restored, _) =
        fingerprint::load_mtime(&built.fp_dir, "main").expect("the marker is still there after the check");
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
        matches!(check(&built), Decision::NeedsRebuild(_)),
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
        matches!(check(&built), Decision::NeedsRebuild(_)),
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
        matches!(check(&built), Decision::NeedsRebuild(_)),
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
        matches!(check(&built), Decision::NeedsRebuild(_)),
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
            Decision::NeedsRebuild(_)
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
            Decision::NeedsRebuild(_)
        ),
        "the Kotlin version is in the fingerprint as well as the settings hash"
    );
}

#[test]
fn a_changed_classpath_needs_a_rebuild() {
    let mut built = BuiltUnit::new();
    build_once(&built);

    built.unit.classpath.push(std::path::PathBuf::from("/deps/new-lib.jar"));

    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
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
    std::fs::remove_file(built.fp_dir.join("main.settings")).expect("mark_complete wrote the settings marker");

    assert!(
        matches!(check(&built), Decision::UpToDate),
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
        matches!(check(&built), Decision::UpToDate),
        "an upgrade must not force a rebuild of an otherwise current project"
    );
}

#[test]
fn mark_complete_writes_both_markers() {
    let built = BuiltUnit::new();
    let Decision::NeedsRebuild(stale) = check(&built) else {
        panic!("the first check has no marker to read");
    };

    incremental::mark_complete(&built.fp_dir, "main", &stale).expect("recording a build succeeds");

    assert_eq!(
        fingerprint::load(&built.fp_dir, "main"),
        Some(fingerprint::compute(&built.unit, "2.3.0")),
        "the fingerprint has to be stored for the slow path, and it is the one the decision \n         carried rather than one recomputed afterwards"
    );
    let (_, count) =
        fingerprint::load_mtime(&built.fp_dir, "main").expect("the mtime marker has to be stored for the fast path");
    assert_eq!(count, 1, "the source count is recorded alongside the mtime");
}

#[test]
fn mark_complete_keeps_units_independent() {
    let built = BuiltUnit::new();
    let mut test_unit = built.unit.clone();
    test_unit.name = "test".into();

    let Decision::NeedsRebuild(stale) = check(&built) else {
        panic!("the first check has no marker to read");
    };
    incremental::mark_complete(&built.fp_dir, "main", &stale).expect("writable");

    assert!(
        fingerprint::load(&built.fp_dir, "test").is_none(),
        "marking main complete must not make test look built"
    );
    assert!(
        matches!(
            incremental::check(&test_unit, &built.fp_dir, "2.3.0"),
            Decision::NeedsRebuild(_)
        ),
        "the test unit has never been compiled"
    );
}

/// A check unit named the way `ops_check` names it, over the same sources.
fn check_unit(built: &BuiltUnit) -> kargo_compiler::unit::CompilationUnit {
    let mut unit = built.unit.clone();
    unit.name = "check".into();
    unit
}

fn check_outputless(unit: &kargo_compiler::unit::CompilationUnit, built: &BuiltUnit) -> Decision {
    incremental::check_without_output(unit, &built.fp_dir, "2.3.0")
}

/// `assemble_unit` hands the check unit the *build's* `classes_dir`, so a
/// populated output directory says a build happened -- not that a check
/// did. Probing it would skip the first check a project ever runs.
#[test]
fn a_check_is_stale_when_a_build_populated_the_output_but_nothing_checked_it() {
    let built = BuiltUnit::new();
    let unit = check_unit(&built);
    build_once(&built);

    assert!(
        built.unit.output_dir.join("MainKt.class").is_file(),
        "the fixture's output directory is populated, which is the whole point here"
    );
    assert!(
        matches!(check_outputless(&unit, &built), Decision::NeedsRebuild(_)),
        "a build's output is not evidence that this unit was ever checked, got {}",
        describe(&check_outputless(&unit, &built))
    );
}

/// The other half of the same trap: a check leaves no artifact, so the markers
/// are the only evidence it ran. An empty output directory must not drag it
/// back to stale the way it does for a build.
#[test]
fn a_checked_unit_stays_up_to_date_with_no_output_of_its_own() {
    let built = BuiltUnit::new();
    let mut unit = check_unit(&built);
    unit.output_dir = built.project.join("build").join("nothing-is-written-here");

    let Decision::NeedsRebuild(stale) = check_outputless(&unit, &built) else {
        panic!("the first check has no marker to read");
    };
    incremental::mark_complete(&built.fp_dir, &unit.name, &stale).expect("the marker is writable");

    assert!(
        !unit.output_dir.exists(),
        "a check writes nothing, so this directory never appears"
    );
    assert!(
        matches!(check_outputless(&unit, &built), Decision::UpToDate),
        "the second check over an unchanged tree is the one that has to be skipped, got {}",
        describe(&check_outputless(&unit, &built))
    );
}

#[test]
fn editing_a_source_makes_a_checked_unit_stale_again() {
    let built = BuiltUnit::new();
    let unit = check_unit(&built);

    let Decision::NeedsRebuild(stale) = check_outputless(&unit, &built) else {
        panic!("the first check has no marker to read");
    };
    incremental::mark_complete(&built.fp_dir, &unit.name, &stale).expect("the marker is writable");
    write(&built.source, "fun main() { println(\"edited\") }");
    rewind_mtime_for(&built, &unit.name);

    assert!(
        matches!(check_outputless(&unit, &built), Decision::NeedsRebuild(_)),
        "an edit has to reach the compiler, or the gate hides a new error, got {}",
        describe(&check_outputless(&unit, &built))
    );
}

/// The markers live side by side under one directory, keyed by unit name. A
/// check that recorded `main` would make the next `build` skip compiling and
/// leave `classes/` empty, so the two must not be able to satisfy each other.
#[test]
fn a_check_marker_does_not_make_the_build_look_current() {
    let built = BuiltUnit::new();
    let unit = check_unit(&built);

    let Decision::NeedsRebuild(stale) = check_outputless(&unit, &built) else {
        panic!("the first check has no marker to read");
    };
    incremental::mark_complete(&built.fp_dir, &unit.name, &stale).expect("the marker is writable");

    assert!(
        fingerprint::load(&built.fp_dir, "main").is_none(),
        "checking must not write the build's marker"
    );
    assert!(
        matches!(check(&built), Decision::NeedsRebuild(_)),
        "the main unit has still never been compiled, got {}",
        describe(&check(&built))
    );
}

/// Rewind one unit's stored mtime so the fast path fails and the comparison
/// falls through to the content fingerprint. [`rewind_mtime`] does the same for
/// the fixture's own unit; this takes the name because a check unit has another.
fn rewind_mtime_for(built: &BuiltUnit, unit_name: &str) {
    fingerprint::save_mtime(&built.fp_dir, unit_name, 1, built.unit.sources.len()).expect("the marker is writable");
}

#[test]
fn the_decision_carries_the_expanded_sources_for_the_compiler() {
    let mut built = BuiltUnit::new();
    let generated = built.project.join("build").join("generated").join("ksp");
    write(&generated.join("Generated.kt"), "class Generated");
    write(&generated.join("notes.txt"), "not a source");
    built.unit.generated_sources = vec![generated.clone()];

    let Decision::NeedsRebuild(stale) = check(&built) else {
        panic!("the first check has no marker to read");
    };

    assert!(
        stale.sources.contains(&built.source) && stale.sources.contains(&generated.join("Generated.kt")),
        "the compiler is handed this list instead of walking the generated directories a          second time, so it has to hold what the unit would have expanded to: {:?}",
        stale.sources
    );
    assert!(
        !stale.sources.contains(&generated.join("notes.txt")),
        "only Kotlin and Java files are sources, which is what keeps the fingerprint's          view and the compiler's the same list"
    );
}
