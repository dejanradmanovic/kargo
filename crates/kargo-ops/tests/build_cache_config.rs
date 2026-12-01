//! `[cache] dir` and `max-size` reach the build cache the build pipeline uses.
//!
//! Both keys parsed and were read by nothing until kargo#221: the pipeline
//! built its cache from the hardcoded defaults, so a configured directory and
//! limit were silently inert. These assert the plumbing, which "it parses"
//! did not.

use std::fs;
use std::path::Path;

use kargo_compiler::fingerprint::Fingerprint;
use kargo_core::config;

/// A global config whose `[cache]` section is the given TOML body.
fn config_with_cache(body: &str) -> config::Global {
    toml::from_str(&format!("[cache]\n{body}")).expect("the fixture config is valid TOML")
}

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
fn a_configured_dir_is_where_entries_are_stored() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("elsewhere");
    let config = config_with_cache(&format!("dir = {:?}\n", root.to_string_lossy()));

    let cache = kargo_ops::build_cache(&config);
    cache
        .put(&fingerprint("configured"), &classes_dir(tmp.path(), "classes", 64))
        .expect("storable");

    assert!(
        root.join("configured").is_dir(),
        "the entry has to land under `[cache] dir`, not under the default: {}",
        root.display()
    );
}

#[test]
fn a_configured_max_size_is_the_limit_entries_are_evicted_against() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let config = config_with_cache(&format!("dir = {:?}\nmax-size = \"4KB\"\n", root.to_string_lossy()));

    let cache = kargo_ops::build_cache(&config);
    let first = fingerprint("first");
    cache
        .put(&first, &classes_dir(tmp.path(), "a", 4096))
        .expect("storable");
    cache
        .put(&fingerprint("second"), &classes_dir(tmp.path(), "b", 4096))
        .expect("storable");

    assert!(
        cache.get(&first).is_none(),
        "two 4KB entries do not fit under a 4KB limit, so the first has to be evicted"
    );
}

#[test]
fn an_unconfigured_cache_keeps_an_ordinary_entry() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let config = config_with_cache(&format!("dir = {:?}\n", root.to_string_lossy()));

    let cache = kargo_ops::build_cache(&config);
    let fp = fingerprint("kept");
    cache.put(&fp, &classes_dir(tmp.path(), "a", 8192)).expect("storable");

    assert!(
        cache.get(&fp).is_some(),
        "`max-size` absent is the 10GB default, not a limit an ordinary build trips"
    );
}

#[test]
fn a_max_size_that_is_not_a_size_falls_back_to_the_default() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let root = tmp.path().join("cache");
    let config = config_with_cache(&format!(
        "dir = {:?}\nmax-size = \"ten gigabytes\"\n",
        root.to_string_lossy()
    ));

    let cache = kargo_ops::build_cache(&config);
    let fp = fingerprint("typo");
    cache.put(&fp, &classes_dir(tmp.path(), "a", 8192)).expect("storable");

    assert!(
        cache.get(&fp).is_some(),
        "a size that does not parse must not read as a handful of bytes, which \
         would evict every entry as it is stored"
    );
}
