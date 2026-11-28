use std::fs;

use kargo_compiler::build_cache::BuildCache;
use kargo_compiler::fingerprint::Fingerprint;

#[test]
fn cache_put_and_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = BuildCache::new(tmp.path().join("cache"), None);
    let fp = Fingerprint {
        hash: "abc123".into(),
    };

    let src_dir = tmp.path().join("classes");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("Main.class"), b"bytecode").unwrap();

    cache.put(&fp, &src_dir).unwrap();
    assert!(cache.get(&fp).is_some());

    let restore_dir = tmp.path().join("restored");
    assert!(cache.restore(&fp, &restore_dir).unwrap());
    assert!(restore_dir.join("Main.class").is_file());
}
