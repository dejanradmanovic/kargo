//! An Android library on the compile classpath.
//!
//! One test, in its own target, because it relocates `KARGO_HOME`: an
//! environment variable belongs to the process, so a second test setting it
//! would race this one. The relocation is what keeps the expansion out of the
//! developer's real artifact store — `assemble` reads the machine-wide cache,
//! and an `.aar` found in a project overlay is expanded into the store.

use std::io::Write;
use std::path::Path;

use kargo_core::dependency::AAR_PACKAGING;
use kargo_core::lockfile::{LockedPackage, Lockfile};

const GROUP: &str = "androidx.appcompat";
const ARTIFACT: &str = "appcompat";
const VERSION: &str = "1.7.0";

fn locked(group: &str, name: &str, packaging: Option<&str>) -> LockedPackage {
    LockedPackage {
        name: name.to_string(),
        group: group.to_string(),
        version: VERSION.to_string(),
        checksum: None,
        source: None,
        scope: Some("compile".to_string()),
        targets: Vec::new(),
        packaging: packaging.map(str::to_string),
        dependencies: Vec::new(),
    }
}

/// Put a file where the project's own `.kargo/dependencies` overlay keeps a
/// coordinate's artifacts.
fn vendored(root: &Path, artifact: &str, filename: &str, bytes: &[u8]) {
    let dir = root
        .join(".kargo")
        .join("dependencies")
        .join(GROUP.replace('.', "/"))
        .join(artifact)
        .join(VERSION);
    std::fs::create_dir_all(&dir).expect("the temp dir is writable");
    std::fs::write(dir.join(filename), bytes).expect("the temp file is writable");
}

fn archive_bytes() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        ("AndroidManifest.xml", &b"<manifest/>"[..]),
        ("classes.jar", &b"not really a jar"[..]),
        ("R.txt", &b"int string app_name 0x0"[..]),
        ("proguard.txt", &b"-keep class **"[..]),
    ] {
        writer.start_file(name, options).expect("an entry");
        writer.write_all(bytes).expect("the entry is writable");
    }
    writer.finish().expect("the archive closes").into_inner()
}

#[test]
fn an_aar_dependency_contributes_its_classes_jar_and_keeps_the_rest() {
    let home = tempfile::tempdir().expect("a temp dir is available");
    std::env::set_var("KARGO_HOME", home.path());

    let project = tempfile::tempdir().expect("a temp dir is available");
    let root = project.path();
    vendored(root, ARTIFACT, "appcompat-1.7.0.aar", &archive_bytes());
    // A plain jar beside it, which has to keep working unchanged.
    vendored(root, "collection", "collection-1.7.0.jar", b"jar");

    let lockfile = Lockfile {
        package: vec![
            locked(GROUP, ARTIFACT, Some(AAR_PACKAGING)),
            locked(GROUP, "collection", None),
        ],
    };

    let cp = kargo_compiler::classpath::assemble(root, &lockfile);

    let names: Vec<String> = cp
        .compile_jars
        .iter()
        .map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string())
        .collect();
    assert!(
        names.contains(&"classes.jar".to_string()),
        "the `.aar` itself is not something a compiler can read; its classes.jar is: {names:?}"
    );
    assert!(
        names.contains(&"collection-1.7.0.jar".to_string()),
        "a jar dependency of an Android target keeps working unchanged: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n.ends_with(".aar")),
        "handing kotlinc the archive would put no classes on the classpath: {names:?}"
    );

    assert_eq!(cp.aars.len(), 1, "the one Android library is reported as one");
    let unpacked = &cp.aars[0];
    assert!(
        unpacked.manifest.is_some() && unpacked.r_txt.is_some() && unpacked.proguard.is_some(),
        "resource compilation and manifest merging need these, so they are exposed \
         rather than thrown away: {unpacked:?}"
    );
}
