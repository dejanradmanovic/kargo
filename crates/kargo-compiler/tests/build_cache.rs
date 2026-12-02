//! The build cache keyed by fingerprint: put, restore, count, size and clean.

use std::fs;
use std::path::Path;

use kargo_compiler::build_cache::BuildCache;
use kargo_compiler::fingerprint::Fingerprint;

fn fingerprint(hash: &str) -> Fingerprint {
    Fingerprint { hash: hash.into() }
}

/// A classes directory holding one file of `size` bytes.
fn classes_dir(root: &Path, name: &str, size: usize) -> std::path::PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).expect("the temp dir is writable");
    fs::write(dir.join("Main.class"), vec![b'x'; size]).expect("the temp file is writable");
    dir
}

#[test]
fn cache_put_and_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let fp = Fingerprint { hash: "abc123".into() };

    let src_dir = tmp.path().join("classes");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("Main.class"), b"bytecode").unwrap();

    cache.put(&fp, &src_dir).unwrap();
    assert!(cache.get(&fp).is_some());

    let restore_dir = tmp.path().join("restored");
    assert!(cache.restore(&fp, &restore_dir).unwrap());
    assert!(restore_dir.join("Main.class").is_file());
}

#[test]
fn an_uncached_fingerprint_is_a_miss() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);

    assert!(
        cache.get(&fingerprint("never-built")).is_none(),
        "nothing was stored under this fingerprint"
    );
}

#[test]
fn restoring_an_uncached_fingerprint_reports_false_rather_than_failing() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let target = tmp.path().join("restored");

    let restored = cache
        .restore(&fingerprint("never-built"), &target)
        .expect("a cache miss is a normal outcome, not an error");

    assert!(!restored, "there was nothing to restore");
    assert!(
        !target.join("Main.class").exists(),
        "a miss must not leave a half-restored output directory behind"
    );
}

#[test]
fn a_different_fingerprint_does_not_hit() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let src = classes_dir(tmp.path(), "classes", 16);
    cache.put(&fingerprint("one"), &src).expect("storable");

    assert!(
        cache.get(&fingerprint("two")).is_none(),
        "entries are keyed by fingerprint, so a changed build cannot reuse one"
    );
}

#[test]
fn nested_class_files_survive_a_round_trip() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let src = tmp.path().join("classes");
    fs::create_dir_all(src.join("com").join("example")).expect("the temp dir is writable");
    fs::write(src.join("com").join("example").join("App.class"), b"inner").expect("the temp file is writable");
    fs::write(src.join("Top.class"), b"top").expect("the temp file is writable");

    let fp = fingerprint("nested");
    cache.put(&fp, &src).expect("storable");
    let target = tmp.path().join("restored");
    assert!(cache.restore(&fp, &target).expect("restorable"));

    assert_eq!(
        fs::read(target.join("com").join("example").join("App.class")).ok(),
        Some(b"inner".to_vec()),
        "package directories have to be preserved, or the classes do not load"
    );
    assert_eq!(fs::read(target.join("Top.class")).ok(), Some(b"top".to_vec()));
}

#[test]
fn storing_the_same_fingerprint_twice_is_not_an_error() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let src = classes_dir(tmp.path(), "classes", 32);
    let fp = fingerprint("twice");

    cache.put(&fp, &src).expect("the first store succeeds");
    cache
        .put(&fp, &src)
        .expect("re-storing an identical build is a no-op, not a conflict");

    assert_eq!(
        cache.entry_count(),
        1,
        "the same fingerprint is one entry however often it is stored"
    );
}

#[test]
fn an_unused_cache_has_no_entries() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert_eq!(
        BuildCache::new(tmp.path().join("never-created"), None).entry_count(),
        0,
        "a cache directory that does not exist holds nothing"
    );
}

#[test]
fn each_fingerprint_is_counted_once() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let src = classes_dir(tmp.path(), "classes", 16);

    cache.put(&fingerprint("a"), &src).expect("storable");
    cache.put(&fingerprint("b"), &src).expect("storable");

    assert_eq!(cache.entry_count(), 2);
}

#[test]
fn cleaning_removes_every_entry_and_reports_what_it_freed() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let src = classes_dir(tmp.path(), "classes", 2048);
    cache.put(&fingerprint("a"), &src).expect("storable");

    let freed = cache.clean().expect("cleaning a temp cache succeeds");

    assert!(freed > 0, "the freed size is what `kargo cache clean` reports");
    assert_eq!(cache.entry_count(), 0);
    assert!(cache.get(&fingerprint("a")).is_none());
}

#[test]
fn cleaning_an_empty_cache_is_not_an_error() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("never-created"), None);

    assert_eq!(
        cache.clean().expect("there is nothing to fail on"),
        0,
        "nothing was cached, so nothing was freed"
    );
}

#[test]
fn the_tracked_size_grows_with_what_is_stored() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);

    let before = cache.size();
    cache
        .put(&fingerprint("a"), &classes_dir(tmp.path(), "a", 4096))
        .expect("storable");

    assert!(
        cache.size() > before,
        "the size is tracked incrementally so `cache stats` need not walk the tree"
    );
}

#[test]
fn rebuild_size_agrees_with_the_tracked_size() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    cache
        .put(&fingerprint("a"), &classes_dir(tmp.path(), "a", 1024))
        .expect("storable");

    assert_eq!(
        cache.rebuild_size(),
        cache.size(),
        "the incremental total has to match a full walk, or stats drift"
    );
}

/// Backdate an entry's LRU marker.
///
/// The marker `put` writes has second granularity, so two entries stored in
/// the same test run tie and the eviction order between them is whatever
/// `read_dir` happened to return. Setting it explicitly is what makes the
/// ordering under test deterministic.
///
/// `timestamp` must be the same width as the epoch seconds `put` writes, or
/// rewriting the marker changes the entry's size and the byte accounting the
/// size assertions rely on drifts.
fn backdate(cache_root: &Path, hash: &str, timestamp: u64) {
    let text = timestamp.to_string();
    assert_eq!(
        text.len(),
        10,
        "use a 10-digit timestamp so the marker keeps its size: {text}"
    );
    fs::write(cache_root.join(hash).join(".kargo-cache-marker"), text)
        .expect("the entry was stored, so its marker is writable");
}

#[test]
fn a_cache_over_its_limit_evicts_the_least_recently_used_entry() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");

    // Fill the cache under a limit nothing trips, so eviction is driven only
    // by the final put below.
    let roomy = BuildCache::new(root.clone(), Some("10GB"));
    roomy
        .put(&fingerprint("oldest"), &classes_dir(tmp.path(), "a", 4096))
        .expect("storable");
    roomy
        .put(&fingerprint("newer"), &classes_dir(tmp.path(), "b", 4096))
        .expect("storable");
    backdate(&root, "oldest", 1_000_000_000);
    backdate(&root, "newer", 1_000_000_001);

    // 6KB leaves room for one 4KB entry plus the new one, so exactly one of
    // the two existing entries has to go.
    let tight = BuildCache::new(root.clone(), Some("6KB"));
    tight
        .put(&fingerprint("newest"), &classes_dir(tmp.path(), "c", 512))
        .expect("storable");

    assert!(
        tight.get(&fingerprint("oldest")).is_none(),
        "the least recently used entry is the one evicted"
    );
    assert!(
        tight.get(&fingerprint("newer")).is_some(),
        "a more recently used entry has to survive the eviction"
    );
    assert!(
        tight.get(&fingerprint("newest")).is_some(),
        "the entry that was just stored has to survive"
    );
}

#[test]
fn eviction_syncs_the_tracked_size() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");

    let roomy = BuildCache::new(root.clone(), Some("10GB"));
    roomy
        .put(&fingerprint("a"), &classes_dir(tmp.path(), "a", 4096))
        .expect("storable");
    backdate(&root, "a", 1_000_000_000);

    let tight = BuildCache::new(root, Some("4KB"));
    tight
        .put(&fingerprint("b"), &classes_dir(tmp.path(), "b", 2048))
        .expect("storable");

    assert_eq!(
        tight.size(),
        tight.rebuild_size(),
        "the tracked total has to be corrected after an eviction, or `cache \
         stats` reports space that is no longer used"
    );
}

#[test]
fn an_entry_within_the_limit_is_kept() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), Some("10GB"));
    let fp = fingerprint("kept");

    cache.put(&fp, &classes_dir(tmp.path(), "a", 4096)).expect("storable");

    assert!(
        cache.get(&fp).is_some(),
        "the default limit is 10GB, so an ordinary build is never evicted"
    );
}

#[test]
fn restoring_removes_a_class_the_cached_entry_does_not_have() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);

    let two = tmp.path().join("two");
    fs::create_dir_all(&two).expect("the temp dir is writable");
    fs::write(two.join("Main.class"), b"main").expect("the temp file is writable");
    fs::write(two.join("Gone.class"), b"gone").expect("the temp file is writable");
    cache.put(&fingerprint("two-classes"), &two).expect("storable");

    let one = tmp.path().join("one");
    fs::create_dir_all(&one).expect("the temp dir is writable");
    fs::write(one.join("Main.class"), b"main").expect("the temp file is writable");
    cache.put(&fingerprint("one-class"), &one).expect("storable");

    let output = tmp.path().join("classes");
    fs::create_dir_all(&output).expect("the temp dir is writable");
    fs::write(output.join("Main.class"), b"main").expect("the temp file is writable");
    fs::write(output.join("Gone.class"), b"gone").expect("the temp file is writable");

    assert!(cache.restore(&fingerprint("one-class"), &output).expect("restorable"));

    assert!(
        !output.join("Gone.class").exists(),
        "copying only creates and overwrites, so a class the entry does not have used to \
         survive the restore and go on reaching the classpath and the jar"
    );
    assert!(
        output.join("Main.class").is_file(),
        "what the entry does hold has to be there afterwards"
    );
}

#[test]
fn the_size_put_records_is_what_a_walk_of_the_entry_finds() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let cache = BuildCache::new(root.clone(), None);

    cache
        .put(&fingerprint("measured"), &classes_dir(tmp.path(), "classes", 4096))
        .expect("storable");

    assert_eq!(
        cache.size(),
        kargo_util::fs::dir_size(&root) - fs::metadata(root.join(".kargo-cache-size")).map_or(0, |m| m.len()),
        "the size is now summed from what the copy reported rather than from a second \
         walk of the tree it just wrote, so the two have to still agree"
    );
}

#[test]
fn putting_a_key_that_is_already_cached_leaves_the_entry_alone() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let fp = fingerprint("already-there");

    let classes = tmp.path().join("classes");
    fs::create_dir_all(&classes).expect("the temp dir is writable");
    fs::write(classes.join("Main.class"), b"first").expect("the temp file is writable");
    cache.put(&fp, &classes).expect("storable");

    // Standing in for a second build of the same state: the key says the
    // inputs are the ones already cached, so the entry needs no rewriting.
    fs::write(classes.join("Main.class"), b"second").expect("the temp file is writable");
    cache.put(&fp, &classes).expect("storable");

    let restored = tmp.path().join("restored");
    assert!(cache.restore(&fp, &restored).expect("restorable"));
    assert_eq!(
        fs::read(restored.join("Main.class")).expect("the restored class is readable"),
        b"first",
        "the key is a digest of every input, so a finished entry under it already holds          what a second put would write and the copy is skipped entirely"
    );
}

#[test]
fn an_entry_an_interrupted_put_left_behind_is_not_a_hit() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let cache = BuildCache::new(root.clone(), None);
    let fp = fingerprint("half-copied");

    let partial = root.join("half-copied");
    fs::create_dir_all(&partial).expect("the temp dir is writable");
    fs::write(partial.join("Main.class"), b"half").expect("the temp file is writable");

    assert!(
        cache.get(&fp).is_none(),
        "the marker is written last, so an entry without one was never finished and          restoring it would hand the build a partial output tree"
    );
    assert!(
        !cache
            .restore(&fp, &tmp.path().join("restored"))
            .expect("a miss is normal"),
        "an unfinished entry is a miss, not a restore"
    );
}

#[test]
fn an_interrupted_put_is_replaced_rather_than_trusted() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let cache = BuildCache::new(root.clone(), None);
    let fp = fingerprint("half-copied");

    let partial = root.join("half-copied");
    fs::create_dir_all(&partial).expect("the temp dir is writable");
    fs::write(partial.join("Stale.class"), b"half").expect("the temp file is writable");

    let classes = tmp.path().join("classes");
    fs::create_dir_all(&classes).expect("the temp dir is writable");
    fs::write(classes.join("Main.class"), b"whole").expect("the temp file is writable");
    cache.put(&fp, &classes).expect("storable");

    let restored = tmp.path().join("restored");
    assert!(cache.restore(&fp, &restored).expect("restorable"));
    assert!(
        restored.join("Main.class").is_file() && !restored.join("Stale.class").exists(),
        "the skip is for finished entries only; an unfinished one has to be rebuilt          from the output rather than completed in place"
    );
}

#[test]
fn a_read_only_cache_stores_nothing_but_still_restores() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let fp = fingerprint("read-only");

    BuildCache::new(root.clone(), None)
        .put(&fp, &classes_dir(tmp.path(), "seeded", 32))
        .expect("storable");

    let read_only = BuildCache::new(root.clone(), None).writing(false);
    read_only
        .put(&fingerprint("not-stored"), &classes_dir(tmp.path(), "fresh", 32))
        .expect("a put that does nothing is not a failure");

    assert!(
        read_only.get(&fingerprint("not-stored")).is_none(),
        "the write side is off, so nothing this build compiled was stored"
    );
    assert!(
        read_only
            .restore(&fp, &tmp.path().join("restored"))
            .expect("restorable"),
        "reading is unaffected: an entry already there is still worth restoring, which is          what makes the key safe to set on a machine with a warm cache"
    );
}
