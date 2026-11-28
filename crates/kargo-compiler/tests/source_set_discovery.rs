use std::collections::BTreeMap;

use kargo_compiler::source_set_discovery::{collect_kotlin_files, discover};
use kargo_core::manifest::Manifest;

fn minimal_manifest(targets: &[&str]) -> Manifest {
    let mut target_map = BTreeMap::new();
    for t in targets {
        target_map.insert(
            t.to_string(),
            kargo_core::target::TargetConfig {
                java_target: None,
                module_kind: None,
                cinterop: None,
                min_sdk: None,
                target_sdk: None,
                compile_sdk: None,
            },
        );
    }
    Manifest {
        package: kargo_core::manifest::PackageMetadata {
            name: "test".into(),
            group: None,
            version: "0.1.0".into(),
            kotlin: "2.3.0".into(),
            description: None,
            authors: vec![],
            license: None,
            repository: None,
            main_class: None,
            ksp_version: None,
        },
        targets: target_map,
        compose: None,
        dependencies: BTreeMap::new(),
        dev_dependencies: BTreeMap::new(),
        target: BTreeMap::new(),
        flavor: BTreeMap::new(),
        plugins: BTreeMap::new(),
        flavors: None,
        hooks: BTreeMap::new(),
        lint: None,
        format: None,
        profile: BTreeMap::new(),
        repositories: BTreeMap::new(),
        workspace: None,
        toolchain: None,
        catalog: None,
        test: None,
        signing: None,
        docker: None,
        ksp: BTreeMap::new(),
        ksp_options: BTreeMap::new(),
        kapt: BTreeMap::new(),
        kapt_options: BTreeMap::new(),
        build_config: BTreeMap::new(),
    }
}

#[test]
fn single_target_layout() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("main/kotlin")).unwrap();
    std::fs::create_dir_all(src.join("test/kotlin")).unwrap();

    let manifest = minimal_manifest(&["jvm"]);
    let result = discover(tmp.path(), &manifest);

    assert_eq!(result.main_sources.len(), 1);
    assert_eq!(result.main_sources[0].name, "main");
    assert_eq!(result.test_sources.len(), 1);
    assert_eq!(result.test_sources[0].name, "test");
}

#[test]
fn kmp_layout() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("commonMain/kotlin")).unwrap();
    std::fs::create_dir_all(src.join("jvmMain/kotlin")).unwrap();

    let manifest = minimal_manifest(&["jvm", "js"]);
    let result = discover(tmp.path(), &manifest);

    assert!(result.main_sources.len() >= 3);
    let names: Vec<&str> = result
        .main_sources
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert!(names.contains(&"commonMain"));
    assert!(names.contains(&"jvmMain"));
    assert!(names.contains(&"jsMain"));
}

#[test]
fn collect_kt_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("src/main/kotlin/com/example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Main.kt"), "fun main() {}").unwrap();
    std::fs::write(dir.join("Helper.kt"), "class Helper").unwrap();
    std::fs::write(dir.join("readme.txt"), "not kotlin").unwrap();

    let files = collect_kotlin_files(&[tmp.path().join("src/main/kotlin")]);
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|f| f.extension().unwrap() == "kt"));
}
