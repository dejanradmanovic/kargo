//! `[source-sets.*]` declarations: directories elsewhere, parents the project
//! wires itself, and groupings the standard hierarchy does not provide.

use std::path::PathBuf;

use kargo_compiler::source_set_discovery::{discover, DiscoveredSources};
use kargo_core::manifest::Manifest;
use kargo_core::source_set::SourceSet;
use kargo_core::target::KotlinTarget;

struct Project {
    dir: tempfile::TempDir,
    manifest: Manifest,
}

impl Project {
    fn new(targets: &[&str], dirs: &[&str], sections: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in dirs {
            std::fs::create_dir_all(dir.path().join("src").join(name).join("kotlin")).unwrap();
        }

        let tables: String = targets.iter().map(|t| format!("[targets.{t}]\n")).collect();
        let manifest = Manifest::parse_toml(&format!(
            r#"
[package]
name = "test"
version = "0.1.0"
kotlin = "2.3.0"
{tables}
{sections}
"#
        ))
        .unwrap();

        Self { dir, manifest }
    }

    fn discover(&self) -> DiscoveredSources {
        discover(self.dir.path(), &self.manifest)
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }
}

fn names(chain: &[&SourceSet]) -> Vec<String> {
    chain.iter().map(|set| set.name.clone()).collect()
}

fn depends_on(sources: &[SourceSet], name: &str) -> Vec<String> {
    sources
        .iter()
        .find(|set| set.name == name)
        .unwrap_or_else(|| panic!("no source set named {name}"))
        .depends_on
        .iter()
        .cloned()
        .collect()
}

fn set_named<'a>(sources: &'a [SourceSet], name: &str) -> &'a SourceSet {
    sources
        .iter()
        .find(|set| set.name == name)
        .unwrap_or_else(|| panic!("no source set named {name}"))
}

#[test]
fn declared_kotlin_dirs_replace_the_convention() {
    let project = Project::new(
        &["jvm"],
        &[],
        r#"
[source-sets.main]
kotlin = ["legacy/src/java", "generated/kotlin"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        set_named(&discovered.main_sources, "main").kotlin_dirs,
        vec![project.at("legacy/src/java"), project.at("generated/kotlin")],
        "a project that cannot move its sources names them instead, and src/main/kotlin stops being read"
    );
}

#[test]
fn declared_resource_dirs_replace_the_convention() {
    let project = Project::new(
        &["jvm"],
        &[],
        r#"
[source-sets.main]
resources = ["legacy/src/resources"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        set_named(&discovered.main_sources, "main").resource_dirs,
        vec![project.at("legacy/src/resources")],
        "resources are declared the same way sources are"
    );
}

#[test]
fn a_declaration_leaves_the_keys_it_omits_to_the_convention() {
    let project = Project::new(
        &["jvm"],
        &[],
        r#"
[source-sets.main]
kotlin = ["legacy/src/java"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        set_named(&discovered.main_sources, "main").resource_dirs,
        vec![project.at("src").join("main").join("resources")],
        "moving the sources is not a statement about the resources"
    );
}

#[test]
fn a_declared_set_exists_without_its_conventional_directory() {
    let project = Project::new(
        &["jvm", "js"],
        &["commonMain"],
        r#"
[source-sets.jvmMain]
kotlin = ["legacy/src/java"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmMain"],
        "the declaration is what says the set exists; there is no src/jvmMain to find"
    );
    assert_eq!(
        set_named(&discovered.main_sources, "jvmMain").kotlin_dirs,
        vec![project.at("legacy/src/java")]
    );
}

#[test]
fn declared_depends_on_replaces_the_inferred_parent() {
    let project = Project::new(
        &["ios-arm64", "macos-arm64"],
        &["commonMain", "appleMain", "iosMain", "iosArm64Main"],
        r#"
[source-sets.iosArm64Main]
depends-on = ["appleMain"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        depends_on(&discovered.main_sources, "iosArm64Main"),
        vec!["appleMain"],
        "the inferred parent was iosMain, and the declaration replaces it rather than adding to it"
    );
    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::IosArm64)),
        vec!["commonMain", "appleMain", "iosArm64Main"],
        "which takes iosMain out of the chain: nothing reaches it any more"
    );
}

#[test]
fn a_grouping_joins_the_chain_of_every_target_it_names() {
    let project = Project::new(
        &["jvm", "android"],
        &["commonMain", "jvmMain", "androidMain"],
        r#"
[source-sets.jvmAndAndroidMain]
depends-on = ["commonMain"]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmAndAndroidMain", "jvmMain"],
        "the default hierarchy has no set shared by JVM and Android, so the manifest declares one"
    );
    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Android)),
        vec!["commonMain", "jvmAndAndroidMain", "androidMain"]
    );
}

#[test]
fn the_set_a_grouping_covers_hangs_off_it() {
    let project = Project::new(
        &["jvm", "android"],
        &["commonMain", "jvmMain", "androidMain"],
        r#"
[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        depends_on(&discovered.main_sources, "jvmMain"),
        vec!["jvmAndAndroidMain"],
        "jvmMain sat under commonMain and now sits under the grouping between them"
    );
}

#[test]
fn a_target_the_grouping_leaves_out_does_not_see_it() {
    let project = Project::new(
        &["jvm", "android", "js"],
        &["commonMain", "jvmMain", "androidMain", "jsMain"],
        r#"
[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Js)),
        vec!["commonMain", "jsMain"],
        "`targets` is the whole of what a grouping compiles into"
    );
}

#[test]
fn a_grouping_is_in_the_chain_when_the_target_has_no_set_of_its_own() {
    let project = Project::new(
        &["jvm", "android"],
        &["commonMain", "jvmAndAndroidMain"],
        r#"
[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmAndAndroidMain"],
        "a project whose JVM and Android code is entirely shared creates no jvmMain, \
         and the grouping still has to be compiled"
    );
}

#[test]
fn a_groupings_tests_are_grouped_with_it() {
    let project = Project::new(
        &["jvm", "android"],
        &[
            "commonMain",
            "jvmMain",
            "jvmTest",
            "jvmAndAndroidMain",
            "jvmAndAndroidTest",
        ],
        r#"
[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.test_chain(KotlinTarget::Jvm)),
        vec!["commonTest", "jvmAndAndroidTest", "jvmTest"],
        "`targets` on a *Main declaration carries to the matching *Test set, the way \
         the inferred hierarchy mirrors itself"
    );
}

#[test]
fn a_grouped_test_set_still_sees_its_own_main() {
    let project = Project::new(
        &["jvm", "android"],
        &["commonMain", "jvmMain", "jvmTest", "jvmAndAndroidMain"],
        r#"
[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert!(
        depends_on(&discovered.test_sources, "jvmTest").contains(&"jvmMain".to_string()),
        "re-parenting replaces the test parent, not the main set a test is written against"
    );
}

#[test]
fn an_explicit_parent_survives_a_grouping() {
    let project = Project::new(
        &["jvm", "android"],
        &["commonMain", "jvmMain", "androidMain"],
        r#"
[source-sets.jvmMain]
depends-on = ["commonMain"]

[source-sets.jvmAndAndroidMain]
targets = ["jvm", "android"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        depends_on(&discovered.main_sources, "jvmMain"),
        vec!["commonMain"],
        "a set the manifest wired itself is not re-wired by a grouping that covers it"
    );
}

#[test]
fn a_grouping_that_depends_on_the_set_it_covers_is_not_made_circular() {
    let project = Project::new(
        &["jvm"],
        &["commonMain", "jvmMain"],
        r#"
[source-sets.legacyMain]
depends-on = ["jvmMain"]
targets = ["jvm"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        depends_on(&discovered.main_sources, "jvmMain"),
        vec!["commonMain"],
        "jvmMain cannot sit both above and below the grouping"
    );
    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmMain", "legacyMain"],
        "so the grouping stays below it"
    );
}

#[test]
fn a_declaration_puts_a_single_target_project_on_the_multiplatform_layout() {
    let project = Project::new(
        &["jvm"],
        &["jvmMain"],
        r#"
[source-sets.jvmMain]
kotlin = ["legacy/src/java"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmMain"],
        "declaring jvmMain means the project is laid out by source set, not as src/main/kotlin"
    );
}

#[test]
fn a_manifest_with_no_declarations_discovers_what_it_always_did() {
    let project = Project::new(
        &["ios-arm64", "macos-arm64"],
        &["commonMain", "appleMain", "iosArm64Main"],
        "",
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::IosArm64)),
        vec!["commonMain", "appleMain", "iosArm64Main"]
    );
}

#[test]
fn a_grouping_moves_only_the_targets_own_set() {
    let project = Project::new(
        &["ios-arm64", "ios-simulator-arm64"],
        &["commonMain", "iosMain"],
        r#"
[source-sets.extraMain]
targets = ["ios-arm64"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::IosSimulatorArm64)),
        vec!["commonMain", "iosMain"],
        "iosMain is shared by both iOS targets, so hanging it off the grouping would \
         compile the grouping into the simulator target the declaration never named"
    );
    assert!(
        names(&discovered.main_chain(KotlinTarget::IosArm64)).contains(&"extraMain".to_string()),
        "while the target it did name still compiles it: {:?}",
        names(&discovered.main_chain(KotlinTarget::IosArm64))
    );
}

#[test]
fn a_grouping_that_reaches_the_covered_set_through_another_is_not_made_circular() {
    let project = Project::new(
        &["jvm"],
        &["commonMain", "jvmMain"],
        r#"
[source-sets.legacyMain]
depends-on = ["middleMain"]
targets = ["jvm"]

[source-sets.middleMain]
depends-on = ["jvmMain"]
"#,
    );

    let discovered = project.discover();

    assert_eq!(
        depends_on(&discovered.main_sources, "jvmMain"),
        vec!["commonMain"],
        "the grouping already sees jvmMain through middleMain, so moving jvmMain under \
         it would close a loop two edges long"
    );
    assert_eq!(
        names(&discovered.main_chain(KotlinTarget::Jvm)),
        vec!["commonMain", "jvmMain", "middleMain", "legacyMain"],
        "and every set still has an order to be compiled in"
    );
}
