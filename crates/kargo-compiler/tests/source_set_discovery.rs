//! Source-set discovery for single-target and KMP layouts, intermediate sets included.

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
    let names: Vec<&str> = result.main_sources.iter().map(|s| s.name.as_str()).collect();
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

/// `depends_on` entries for one source set, by name.
fn depends_on(sources: &[kargo_core::source_set::SourceSet], name: &str) -> Vec<String> {
    sources
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no source set named {name}: {:?}", names(sources)))
        .depends_on
        .iter()
        .cloned()
        .collect()
}

fn names(sources: &[kargo_core::source_set::SourceSet]) -> Vec<&str> {
    sources.iter().map(|s| s.name.as_str()).collect()
}

/// A KMP project: `src/commonMain` present, so the KMP layout is chosen.
fn kmp_project(targets: &[&str]) -> (tempfile::TempDir, Manifest) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/commonMain/kotlin")).unwrap();
    let manifest = minimal_manifest(targets);
    (tmp, manifest)
}

#[test]
fn two_apple_targets_get_a_shared_intermediate_source_set() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "macos-arm64"]);

    let result = discover(tmp.path(), &manifest);

    assert!(
        names(&result.main_sources).contains(&"appleMain"),
        "code shared between two Apple targets needs somewhere to live: {:?}",
        names(&result.main_sources)
    );
    assert!(
        names(&result.test_sources).contains(&"appleTest"),
        "and so do its tests: {:?}",
        names(&result.test_sources)
    );
}

#[test]
fn an_intermediate_main_depends_on_its_parent_in_the_hierarchy() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "macos-arm64"]);

    let result = discover(tmp.path(), &manifest);

    let apple = depends_on(&result.main_sources, "appleMain");
    assert!(
        apple.iter().any(|d| d.ends_with("Main")),
        "appleMain has to sit under something, or `expect`/`actual` cannot resolve: {apple:?}"
    );
}

#[test]
fn an_intermediate_test_depends_on_both_its_parent_test_and_its_own_main() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "macos-arm64"]);

    let result = discover(tmp.path(), &manifest);

    let apple_test = depends_on(&result.test_sources, "appleTest");
    assert!(
        apple_test.contains(&"appleMain".to_string()),
        "a test source set sees its own main: {apple_test:?}"
    );
    assert!(
        apple_test.iter().any(|d| d.ends_with("Test")),
        "and inherits the test utilities above it: {apple_test:?}"
    );
}

#[test]
fn a_leaf_target_depends_on_its_nearest_ancestor() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "macos-arm64"]);

    let result = discover(tmp.path(), &manifest);

    let ios = depends_on(&result.main_sources, "iosArm64Main");
    assert!(
        ios.contains(&"iosMain".to_string()),
        "the hierarchy is iosArm64 -> ios -> apple -> native -> common, so the \
         leaf hangs off `ios` and not off `apple` or `common`: {ios:?}"
    );
    assert!(
        names(&result.main_sources).contains(&"iosMain"),
        "the intermediate it depends on has to exist: {:?}",
        names(&result.main_sources)
    );
}

#[test]
fn a_single_target_kmp_project_hangs_its_leaf_off_common() {
    let (tmp, manifest) = kmp_project(&["jvm"]);

    let result = discover(tmp.path(), &manifest);

    assert!(
        depends_on(&result.main_sources, "jvmMain").contains(&"commonMain".to_string()),
        "with no intermediate to share, the leaf depends on common directly"
    );
}

#[test]
fn common_is_never_added_as_an_intermediate() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "macos-arm64", "linux-x64"]);

    let result = discover(tmp.path(), &manifest);

    let common_count = result.main_sources.iter().filter(|s| s.name == "commonMain").count();
    assert_eq!(
        common_count,
        1,
        "commonMain is added once up front, and must not be re-added as an \
         intermediate: {:?}",
        names(&result.main_sources)
    );
}

#[test]
fn every_source_set_is_declared_exactly_once() {
    let (tmp, manifest) = kmp_project(&["ios-arm64", "ios-x64", "macos-arm64", "linux-x64", "jvm"]);

    let result = discover(tmp.path(), &manifest);

    for sources in [&result.main_sources, &result.test_sources] {
        let mut seen = names(sources);
        let before = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen.len(),
            before,
            "a duplicated source set would compile the same files twice: {:?}",
            names(sources)
        );
    }
}

#[test]
fn an_unparseable_target_name_is_skipped() {
    let (tmp, manifest) = kmp_project(&["jvm", "not-a-real-target"]);

    let result = discover(tmp.path(), &manifest);

    assert!(
        !names(&result.main_sources)
            .iter()
            .any(|n| n.contains("not-a-real-target")),
        "a target Kargo does not know has no source set layout: {:?}",
        names(&result.main_sources)
    );
    assert!(
        names(&result.main_sources).contains(&"jvmMain"),
        "and it must not stop the targets around it being discovered"
    );
}
