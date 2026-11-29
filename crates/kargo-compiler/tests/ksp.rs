mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kargo_compiler::plugins::ksp::{
    auto_provisioned_ksp_jars, build_ksp1_args, is_ksp2, references_generated_imports,
    resolve_ksp_version, KspToolchain,
};
use kargo_compiler::plugins::{ProcessorInfo, ProcessorKind};
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;
use support::write;

const KSP_GROUP: &str = "com.google.devtools.ksp";

fn manifest(body: &str) -> Manifest {
    Manifest::parse_toml(&format!(
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
    ))
    .expect("the test manifest is valid TOML")
}

fn processor(kind: ProcessorKind, artifact: &str) -> ProcessorInfo {
    ProcessorInfo {
        name: artifact.to_string(),
        group: "com.example".to_string(),
        artifact: artifact.to_string(),
        version: "1.0.0".to_string(),
        kind,
    }
}

/// Place a JAR where `LocalCache` looks for it.
fn cache_jar(project: &Path, group: &str, artifact: &str, version: &str) -> PathBuf {
    let jar = project
        .join(".kargo")
        .join("dependencies")
        .join(group.replace('.', "/"))
        .join(artifact)
        .join(version)
        .join(format!("{artifact}-{version}.jar"));
    write(&jar, "not really a jar");
    jar
}

// -- is_ksp2 ---------------------------------------------------------------

#[test]
fn is_ksp2_treats_a_hyphenated_version_as_ksp1() {
    // KSP1 versions are `<kotlinVersion>-<kspVersion>`.
    for version in ["2.2.21-2.0.5", "1.9.24-1.0.20", "2.3.0-2.0.0"] {
        assert!(
            !is_ksp2(version),
            "`{version}` is the KSP1 compiler-plugin format"
        );
    }
}

#[test]
fn is_ksp2_accepts_a_standalone_version_from_2_3_on() {
    for version in ["2.3.0", "2.3.6", "2.4.0", "3.0.0"] {
        assert!(is_ksp2(version), "`{version}` is a KSP2 standalone release");
    }
}

#[test]
fn is_ksp2_rejects_a_standalone_version_before_2_3() {
    for version in ["2.2.21", "2.0.0", "1.9.24"] {
        assert!(
            !is_ksp2(version),
            "`{version}` predates the standalone KSP2 runner"
        );
    }
}

#[test]
fn is_ksp2_rejects_what_it_cannot_read_as_a_version() {
    for version in ["", "2", "not-a-version", "x.y.z"] {
        assert!(
            !is_ksp2(version),
            "`{version}` is not recognisable, so the safer KSP1 path is taken"
        );
    }
}

// -- resolve_ksp_version ---------------------------------------------------

#[test]
fn resolve_ksp_version_prefers_an_explicit_setting() {
    let manifest = manifest("ksp-version = \"2.2.21-2.0.5\"\n");

    assert_eq!(
        resolve_ksp_version(&manifest),
        "2.2.21-2.0.5",
        "an explicit ksp-version is what pins KSP1 for a project that needs it"
    );
}

#[test]
fn resolve_ksp_version_falls_back_to_the_kotlin_version() {
    assert_eq!(
        resolve_ksp_version(&manifest("")),
        "2.3.0",
        "KSP2 releases track the Kotlin version, so it is the default"
    );
}

// -- auto_provisioned_ksp_jars --------------------------------------------

#[test]
fn no_jars_are_provisioned_without_a_ksp_version() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        auto_provisioned_ksp_jars("", &LocalCache::new(tmp.path())).is_empty(),
        "a project not using KSP provisions nothing"
    );
}

#[test]
fn ksp1_provisions_the_two_compiler_plugin_jars() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let coords = auto_provisioned_ksp_jars("2.2.21-2.0.5", &LocalCache::new(tmp.path()));

    let artifacts: Vec<&str> = coords.iter().map(|(_, a, _)| a.as_str()).collect();
    assert_eq!(
        artifacts,
        vec!["symbol-processing-cmdline", "symbol-processing-api"],
        "KSP1 runs as a kotlinc plugin, so only those two are needed"
    );
    assert!(
        coords
            .iter()
            .all(|(g, _, v)| g == KSP_GROUP && v == "2.2.21-2.0.5"),
        "every entry carries the requested version: {coords:?}"
    );
}

#[test]
fn ksp2_provisions_the_standalone_jars_and_its_coroutines_dependency() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    let coords = auto_provisioned_ksp_jars("2.3.0", &LocalCache::new(tmp.path()));

    let artifacts: Vec<&str> = coords.iter().map(|(_, a, _)| a.as_str()).collect();
    assert_eq!(
        artifacts,
        vec![
            "symbol-processing-aa",
            "symbol-processing-api",
            "symbol-processing-common-deps",
            "kotlinx-coroutines-core-jvm",
        ],
        "all four have to be protected from cache pruning, or the next build re-downloads"
    );
    assert_eq!(
        coords.last().map(|(_, _, v)| v.as_str()),
        Some("1.8.0-intellij-14"),
        "with no POM cached the built-in default version is used"
    );
}

#[test]
fn ksp2_reads_the_coroutines_version_out_of_the_cached_pom() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = LocalCache::new(tmp.path());
    let pom = cache
        .artifact_dir(KSP_GROUP, "symbol-processing-aa", "2.3.0")
        .join("symbol-processing-aa-2.3.0.pom");
    write(
        &pom,
        r#"<project>
  <dependencies>
    <dependency>
      <groupId>org.jetbrains.kotlin</groupId>
      <artifactId>kotlin-stdlib</artifactId>
      <version>2.3.0</version>
    </dependency>
    <dependency>
      <groupId>org.jetbrains.intellij.deps.kotlinx</groupId>
      <artifactId>kotlinx-coroutines-core-jvm</artifactId>
      <version>1.9.0-intellij-99</version>
    </dependency>
  </dependencies>
</project>"#,
    );

    let coords = auto_provisioned_ksp_jars("2.3.0", &cache);

    assert_eq!(
        coords.last().map(|(_, _, v)| v.as_str()),
        Some("1.9.0-intellij-99"),
        "the version KSP actually depends on has to be the one protected, or \
         pruning removes the JAR the next build needs"
    );
}

#[test]
fn ksp2_falls_back_when_the_pom_names_no_coroutines_dependency() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = LocalCache::new(tmp.path());
    let pom = cache
        .artifact_dir(KSP_GROUP, "symbol-processing-aa", "2.3.0")
        .join("symbol-processing-aa-2.3.0.pom");
    write(
        &pom,
        "<project><dependencies><dependency>\
         <groupId>org.jetbrains.kotlin</groupId>\
         <artifactId>kotlin-stdlib</artifactId><version>2.3.0</version>\
         </dependency></dependencies></project>",
    );

    let coords = auto_provisioned_ksp_jars("2.3.0", &cache);

    assert_eq!(
        coords.last().map(|(_, _, v)| v.as_str()),
        Some("1.8.0-intellij-14"),
        "a POM without the dependency is not an error, just no better answer"
    );
}

// -- build_ksp1_args -------------------------------------------------------

/// A KSP1 toolchain with both plugin JARs, plus a cached processor JAR.
fn ksp1_setup(project: &Path) -> (KspToolchain, Vec<ProcessorInfo>) {
    let toolchain = KspToolchain::Ksp1 {
        cmdline_jar: cache_jar(
            project,
            KSP_GROUP,
            "symbol-processing-cmdline",
            "2.2.21-2.0.5",
        ),
        api_jar: cache_jar(project, KSP_GROUP, "symbol-processing-api", "2.2.21-2.0.5"),
    };
    let processor = processor(ProcessorKind::Ksp, "koin-ksp-compiler");
    cache_jar(
        project,
        &processor.group,
        &processor.artifact,
        &processor.version,
    );
    (toolchain, vec![processor])
}

#[test]
fn build_ksp1_args_declares_the_plugin_and_every_output_dir() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let generated = project.join("generated");
    let (toolchain, processors) = ksp1_setup(project);

    let args = build_ksp1_args(
        &processors,
        &LocalCache::new(project),
        &toolchain,
        &[],
        &generated,
        project,
        &BTreeMap::new(),
    );

    let joined = args.join("\n");
    assert_eq!(
        args.iter().filter(|a| a.starts_with("-Xplugin=")).count(),
        2,
        "KSP1 needs both the cmdline and api JARs on -Xplugin: {args:?}"
    );
    assert!(
        args.iter().any(|a| a == "-Xallow-no-source-files"),
        "a KSP-only pass may legitimately have nothing to compile: {args:?}"
    );
    for option in [
        "apclasspath",
        "projectBaseDir",
        "kotlinOutputDir",
        "javaOutputDir",
        "classOutputDir",
        "resourceOutputDir",
        "kspOutputDir",
        "cachesDir",
        "incremental=false",
    ] {
        assert!(
            joined.contains(option),
            "the plugin needs `{option}` or it fails at run time: {joined}"
        );
    }
}

#[test]
fn build_ksp1_args_creates_the_output_directories_it_names() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let generated = project.join("generated");
    let (toolchain, processors) = ksp1_setup(project);

    build_ksp1_args(
        &processors,
        &LocalCache::new(project),
        &toolchain,
        &[],
        &generated,
        project,
        &BTreeMap::new(),
    );

    let ksp = generated.join("ksp");
    for sub in ["kotlin", "java", "classes", "resources", "caches"] {
        assert!(
            ksp.join(sub).is_dir(),
            "the plugin does not create its own output dirs, so `{sub}` must exist"
        );
    }
}

#[test]
fn build_ksp1_args_forwards_processor_options() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let (toolchain, processors) = ksp1_setup(project);
    let mut options = BTreeMap::new();
    options.insert("KOIN_CONFIG_CHECK".to_string(), "true".to_string());

    let args = build_ksp1_args(
        &processors,
        &LocalCache::new(project),
        &toolchain,
        &[],
        &project.join("generated"),
        project,
        &options,
    );

    assert!(
        args.iter()
            .any(|a| a.ends_with("apoption=KOIN_CONFIG_CHECK=true")),
        "a processor option set in Kargo.toml has to reach the processor: {args:?}"
    );
}

#[test]
fn build_ksp1_args_adds_the_processor_scope_jars_once() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let (toolchain, processors) = ksp1_setup(project);
    let cache = LocalCache::new(project);
    let already_on_the_classpath = cache
        .get_jar("com.example", "koin-ksp-compiler", "1.0.0", None)
        .expect("ksp1_setup cached the processor JAR");
    let extra = cache_jar(project, "com.example", "scope-only", "1.0.0");

    let args = build_ksp1_args(
        &processors,
        &cache,
        &toolchain,
        &[already_on_the_classpath, extra],
        &project.join("generated"),
        project,
        &BTreeMap::new(),
    );

    let apclasspath = args
        .iter()
        .find(|a| a.contains("apclasspath="))
        .expect("the processor classpath is always passed");
    // Count entries, not substrings: the artifact name appears in both the
    // directory and the file name of a single cached path.
    let entries: Vec<&str> = apclasspath
        .split_once("apclasspath=")
        .expect("the option was located by this prefix")
        .1
        .split(if cfg!(windows) { ';' } else { ':' })
        .collect();

    assert_eq!(
        entries
            .iter()
            .filter(|e| e.ends_with("koin-ksp-compiler-1.0.0.jar"))
            .count(),
        1,
        "a scope JAR already on the classpath must not be added twice: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| e.ends_with("scope-only-1.0.0.jar")),
        "a scope JAR not already present has to be added: {entries:?}"
    );
}

#[test]
fn build_ksp1_args_is_empty_for_a_ksp2_toolchain() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let (_, processors) = ksp1_setup(project);
    let ksp2 = KspToolchain::Ksp2 {
        aa_jar: PathBuf::from("/aa.jar"),
        api_jar: PathBuf::from("/api.jar"),
        common_deps_jar: PathBuf::from("/deps.jar"),
        coroutines_jar: PathBuf::from("/coroutines.jar"),
    };

    let args = build_ksp1_args(
        &processors,
        &LocalCache::new(project),
        &ksp2,
        &[],
        &project.join("generated"),
        project,
        &BTreeMap::new(),
    );

    assert!(
        args.is_empty(),
        "KSP2 runs standalone, so there are no kotlinc plugin args: {args:?}"
    );
}

#[test]
fn build_ksp1_args_is_empty_without_a_ksp_processor() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let (toolchain, _) = ksp1_setup(project);
    let kapt_only = vec![processor(ProcessorKind::Kapt, "dagger-compiler")];

    let args = build_ksp1_args(
        &kapt_only,
        &LocalCache::new(project),
        &toolchain,
        &[],
        &project.join("generated"),
        project,
        &BTreeMap::new(),
    );

    assert!(
        args.is_empty(),
        "a KAPT-only project must not run a KSP pass: {args:?}"
    );
}

#[test]
fn build_ksp1_args_is_empty_when_no_processor_jar_is_cached() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let project = tmp.path();
    let toolchain = KspToolchain::Ksp1 {
        cmdline_jar: cache_jar(
            project,
            KSP_GROUP,
            "symbol-processing-cmdline",
            "2.2.21-2.0.5",
        ),
        api_jar: cache_jar(project, KSP_GROUP, "symbol-processing-api", "2.2.21-2.0.5"),
    };

    let args = build_ksp1_args(
        &[processor(ProcessorKind::Ksp, "never-downloaded")],
        &LocalCache::new(project),
        &toolchain,
        &[],
        &project.join("generated"),
        project,
        &BTreeMap::new(),
    );

    assert!(
        args.is_empty(),
        "running the plugin with an empty processor classpath would do nothing: {args:?}"
    );
}

// -- references_generated_imports -----------------------------------------

#[test]
fn a_file_importing_ksp_generated_code_is_recognised() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("App.kt");
    write(
        &source,
        "package com.example\n\nimport com.example.ksp.generated.defaultModule\n\nfun main() {}\n",
    );

    assert!(
        references_generated_imports(&source),
        "KSP1 runs the frontend over its inputs, so this file cannot be in the pass"
    );
}

#[test]
fn a_file_importing_a_generated_package_is_recognised() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("App.kt");
    write(&source, "import com.example.generated.Thing\n");

    assert!(references_generated_imports(&source));
}

#[test]
fn a_file_importing_a_dagger_component_is_recognised() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("App.kt");
    write(&source, "import com.example.DaggerAppComponent;\n");

    assert!(
        references_generated_imports(&source),
        "Dagger prefixes its generated classes, and the trailing semicolon has to \
         be tolerated"
    );
}

#[test]
fn an_ordinary_file_is_not_recognised() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("App.kt");
    write(
        &source,
        "package com.example\n\nimport kotlin.math.max\nimport org.koin.core.Koin\n\nfun main() {}\n",
    );

    assert!(
        !references_generated_imports(&source),
        "a file importing only real code belongs in the KSP pass"
    );
}

#[test]
fn only_the_first_lines_are_scanned_for_imports() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let source = tmp.path().join("App.kt");
    let padding = "// filler\n".repeat(50);
    write(
        &source,
        &format!("{padding}import com.example.generated.Thing\n"),
    );

    assert!(
        !references_generated_imports(&source),
        "imports live at the top of a Kotlin file, so the scan is bounded"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_not_recognised() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(
        !references_generated_imports(&tmp.path().join("gone.kt")),
        "an unreadable file is not evidence of a generated import"
    );
}
