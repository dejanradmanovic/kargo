use std::path::PathBuf;

use kargo_compiler::classpath::to_classpath_string;

#[test]
fn classpath_string_format() {
    let jars = vec![PathBuf::from("/a/b.jar"), PathBuf::from("/c/d.jar")];
    let s = to_classpath_string(&jars);
    assert!(s.contains("/a/b.jar"));
    assert!(s.contains("/c/d.jar"));
}
