mod support;

use std::path::{Path, PathBuf};

use kargo_compiler::fingerprint::{self, Fingerprint};
use kargo_core::target::KotlinTarget;
use support::{unit, write};

// -- storage_dir -----------------------------------------------------------

#[test]
fn storage_dir_keeps_each_target_and_profile_apart() {
    let project = Path::new("/project");

    let dev = fingerprint::storage_dir(project, "jvm", "dev");
    let release = fingerprint::storage_dir(project, "jvm", "release");
    let android = fingerprint::storage_dir(project, "android", "dev");

    assert_eq!(
        dev,
        project
            .join(".kargo")
            .join("fingerprints")
            .join("jvm")
            .join("dev"),
        "fingerprints live under .kargo/, not in build/, so a clean of build/ keeps them"
    );
    assert_ne!(
        dev, release,
        "a dev build and a release build must not share a fingerprint"
    );
    assert_ne!(
        dev, android,
        "two targets must not share a fingerprint either"
    );
}

// -- compute ---------------------------------------------------------------

/// Compute a fingerprint for a one-source unit, letting the caller mutate it.
fn fingerprint_of(
    tmp: &Path,
    mutate: impl FnOnce(&mut kargo_compiler::unit::CompilationUnit),
) -> Fingerprint {
    let source = tmp.join("src").join("Main.kt");
    if !source.is_file() {
        write(&source, "fun main() {}");
    }
    let mut u = unit("main", tmp.join("out"));
    u.sources = vec![source];
    mutate(&mut u);
    fingerprint::compute(&u, "2.3.0")
}

#[test]
fn compute_is_deterministic_for_identical_inputs() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let first = fingerprint_of(tmp.path(), |_| {});
    let again = fingerprint_of(tmp.path(), |_| {});

    assert_eq!(
        first, again,
        "an unchanged unit has to hash the same, or every build recompiles"
    );
    assert_eq!(
        first.hash.len(),
        64,
        "the fingerprint is a hex SHA-256: {}",
        first.hash
    );
}

#[test]
fn compute_tracks_source_contents_not_just_paths() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("src").join("Main.kt");
    write(&source, "fun main() {}");

    let before = fingerprint_of(tmp.path(), |_| {});
    write(&source, "fun main() { println(1) }");
    let after = fingerprint_of(tmp.path(), |_| {});

    assert_ne!(
        before, after,
        "editing a source file has to change the fingerprint"
    );
}

#[test]
fn compute_distinguishes_every_input_that_changes_the_output() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let baseline = fingerprint_of(tmp.path(), |_| {});

    let cases: Vec<(&str, Fingerprint)> = vec![
        (
            "unit name",
            fingerprint_of(tmp.path(), |u| u.name = "test".into()),
        ),
        (
            "target",
            fingerprint_of(tmp.path(), |u| u.target = KotlinTarget::Android),
        ),
        (
            "test flag",
            fingerprint_of(tmp.path(), |u| u.is_test = true),
        ),
        (
            "compiler args",
            fingerprint_of(tmp.path(), |u| u.compiler_args = vec!["-Werror".into()]),
        ),
        (
            "classpath",
            fingerprint_of(tmp.path(), |u| {
                u.classpath = vec![PathBuf::from("/d/lib.jar")]
            }),
        ),
        (
            "processor jars",
            fingerprint_of(tmp.path(), |u| {
                u.processor_jars = vec![PathBuf::from("/d/proc.jar")]
            }),
        ),
    ];

    for (what, fp) in cases {
        assert_ne!(
            baseline, fp,
            "changing the {what} has to change the fingerprint, or the change is \
             silently not rebuilt"
        );
    }
}

#[test]
fn compute_changes_with_the_kotlin_version() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("Main.kt");
    write(&source, "fun main() {}");
    let mut u = unit("main", tmp.path().join("out"));
    u.sources = vec![source];

    assert_ne!(
        fingerprint::compute(&u, "2.3.0"),
        fingerprint::compute(&u, "2.2.0"),
        "a compiler upgrade has to invalidate the cache — the bytecode differs"
    );
}

#[test]
fn compute_ignores_classpath_order_but_not_membership() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let a = PathBuf::from("/deps/a.jar");
    let b = PathBuf::from("/deps/b.jar");

    let one = fingerprint_of(tmp.path(), |u| u.classpath = vec![a.clone(), b.clone()]);
    let other = fingerprint_of(tmp.path(), |u| u.classpath = vec![b.clone(), a.clone()]);

    assert_eq!(
        one, other,
        "the classpath is sorted before hashing, so resolution order does not \
         cause a spurious rebuild"
    );
}

#[test]
fn compute_hashes_classpath_file_names_not_full_paths() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let one = fingerprint_of(tmp.path(), |u| {
        u.classpath = vec![PathBuf::from("/home/a/.kargo/lib.jar")]
    });
    let other = fingerprint_of(tmp.path(), |u| {
        u.classpath = vec![PathBuf::from("/home/b/.kargo/lib.jar")]
    });

    assert_eq!(
        one, other,
        "only the JAR file name is hashed, so the same dependency cached under a \
         different home does not force a rebuild"
    );
}

#[test]
fn compute_skips_sources_it_cannot_read() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let mut u = unit("main", tmp.path().join("out"));
    u.sources = vec![tmp.path().join("gone.kt")];

    let fp = fingerprint::compute(&u, "2.3.0");

    assert_eq!(
        fp.hash.len(),
        64,
        "an unreadable source contributes nothing rather than panicking"
    );
}

#[test]
fn compute_includes_generated_sources() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let generated = tmp.path().join("generated");

    let without = fingerprint_of(tmp.path(), |_| {});
    write(&generated.join("BuildConfig.kt"), "object BuildConfig");
    let with = fingerprint_of(tmp.path(), |u| {
        u.generated_sources = vec![generated.clone()]
    });

    assert_ne!(
        without, with,
        "generated code is compiled too, so it belongs in the fingerprint"
    );
}

// -- max_mtime -------------------------------------------------------------

#[test]
fn max_mtime_is_nonzero_for_a_real_source() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("Main.kt");
    write(&source, "fun main() {}");
    let mut u = unit("main", tmp.path().join("out"));
    u.sources = vec![source];

    assert!(
        fingerprint::max_mtime(&u) > 0,
        "a file that exists has a modification time"
    );
}

#[test]
fn max_mtime_is_zero_when_nothing_can_be_stated() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let mut u = unit("main", tmp.path().join("out"));
    u.sources = vec![tmp.path().join("gone.kt")];
    u.generated_sources = vec![tmp.path().join("no-such-dir")];

    assert_eq!(
        fingerprint::max_mtime(&u),
        0,
        "a unit with no readable inputs reports 0 rather than failing"
    );
}

#[test]
fn max_mtime_reaches_into_nested_generated_directories() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let generated = tmp.path().join("generated");
    write(&generated.join("deep").join("nested").join("Gen.kt"), "x");

    let mut u = unit("main", tmp.path().join("out"));
    u.generated_sources = vec![generated];

    assert!(
        fingerprint::max_mtime(&u) > 0,
        "a generated file at any depth has to count, or regenerating it is missed"
    );
}

// -- mtime marker persistence ---------------------------------------------

#[test]
fn mtime_round_trips_through_the_marker_file() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let fp_dir = tmp.path().join("fingerprints");

    fingerprint::save_mtime(&fp_dir, "main", 12_345, 7).expect("the marker is writable");

    assert_eq!(
        fingerprint::load_mtime(&fp_dir, "main"),
        Some((12_345, 7)),
        "both the timestamp and the source count have to survive"
    );
}

#[test]
fn save_mtime_creates_the_fingerprint_directory() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let fp_dir = tmp.path().join("a").join("b").join("c");

    fingerprint::save_mtime(&fp_dir, "main", 1, 1)
        .expect("the first build has no fingerprint directory yet");

    assert!(fp_dir.is_dir(), "the nested path was created");
}

#[test]
fn load_mtime_accepts_a_marker_written_before_counts_were_stored() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    // Markers from an older Kargo hold only the timestamp. Rejecting them would
    // force a full rebuild on the first build after an upgrade.
    write(&tmp.path().join("main.mtime"), "999\n");

    assert_eq!(
        fingerprint::load_mtime(tmp.path(), "main"),
        Some((999, 0)),
        "a count of 0 is the sentinel for `unknown`"
    );
}

#[test]
fn load_mtime_rejects_a_marker_it_cannot_parse() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    write(&tmp.path().join("main.mtime"), "not-a-number");
    write(&tmp.path().join("other.mtime"), "123 not-a-count");

    assert_eq!(
        fingerprint::load_mtime(tmp.path(), "main"),
        None,
        "a corrupt marker reads as absent, which forces a rebuild"
    );
    assert_eq!(fingerprint::load_mtime(tmp.path(), "other"), None);
}

#[test]
fn load_mtime_without_a_marker_is_none() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert_eq!(fingerprint::load_mtime(tmp.path(), "main"), None);
}

#[test]
fn mtime_markers_are_kept_per_unit() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    fingerprint::save_mtime(tmp.path(), "main", 100, 1).expect("writable");
    fingerprint::save_mtime(tmp.path(), "test", 200, 2).expect("writable");

    assert_eq!(fingerprint::load_mtime(tmp.path(), "main"), Some((100, 1)));
    assert_eq!(
        fingerprint::load_mtime(tmp.path(), "test"),
        Some((200, 2)),
        "main and test compile separately, so their markers cannot collide"
    );
}

// -- fingerprint persistence ----------------------------------------------

#[test]
fn fingerprint_round_trips_through_disk() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let fp = Fingerprint {
        hash: "a".repeat(64),
    };

    fingerprint::save(tmp.path(), "main", &fp).expect("the fingerprint is writable");

    assert_eq!(fingerprint::load(tmp.path(), "main"), Some(fp));
}

#[test]
fn load_trims_whitespace_around_a_stored_hash() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let hash = "b".repeat(64);
    write(
        &fingerprint::fingerprint_path(tmp.path(), "main"),
        &format!("  {hash}\n"),
    );

    assert_eq!(
        fingerprint::load(tmp.path(), "main").map(|f| f.hash),
        Some(hash),
        "a trailing newline must not read as a different fingerprint"
    );
}

#[test]
fn save_creates_the_fingerprint_directory() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let fp_dir = tmp.path().join("deep").join("fingerprints");

    fingerprint::save(
        &fp_dir,
        "main",
        &Fingerprint {
            hash: "c".repeat(64),
        },
    )
    .expect("the first build has no fingerprint directory yet");

    assert!(fp_dir.is_dir());
}

#[test]
fn load_without_a_stored_fingerprint_is_none() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert_eq!(fingerprint::load(tmp.path(), "main"), None);
}

#[test]
fn fingerprint_path_is_named_after_the_unit() {
    let fp_dir = Path::new("/fp");

    assert_eq!(
        fingerprint::fingerprint_path(fp_dir, "main"),
        fp_dir.join("main.txt")
    );
    assert_ne!(
        fingerprint::fingerprint_path(fp_dir, "main"),
        fingerprint::fingerprint_path(fp_dir, "test")
    );
}
