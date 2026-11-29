//! Processor detection and KSP1 toolchain resolution.
//!
//! `ensure_maven_jar` returns early when the JAR is already in the project
//! cache, so seeding the cache reaches the KSP1 resolver without a download.
//! The KSP2 path is not here: it fetches from GitHub releases, which no amount
//! of cache seeding avoids.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kargo_compiler::plugins::{
    self, detect_processors, ensure_ksp_toolchain, ensure_maven_jar, is_ksp2, resolve_ksp_version,
    KspToolchain, ProcessorKind,
};
use kargo_core::manifest::Manifest;
use kargo_maven::cache::LocalCache;

const KSP_GROUP: &str = "com.google.devtools.ksp";
/// A two-part version, which is what marks a release as KSP1.
const KSP1_VERSION: &str = "2.0.21-1.0.28";

fn manifest(body: &str) -> Manifest {
    Manifest::parse_toml(&format!(
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\n{body}"
    ))
    .expect("the test manifest is valid TOML")
}

fn cache(root: &std::path::Path) -> LocalCache {
    LocalCache::from_root(root.to_path_buf())
}

/// Put a placeholder JAR in the cache so `ensure_maven_jar` finds it.
fn seed_jar(cache: &LocalCache, group: &str, artifact: &str, version: &str) -> PathBuf {
    cache
        .put_jar(group, artifact, version, None, b"not really a jar")
        .expect("the temp cache is writable")
}

// -- detect_processors -----------------------------------------------------

#[test]
fn processors_are_detected_from_both_sections() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let m = manifest(
        "\n[ksp]\nroom = \"androidx.room:room-compiler:2.6.1\"\n\
         \n[kapt]\ndagger = \"com.google.dagger:dagger-compiler:2.51\"\n",
    );

    let processors = detect_processors(&m, &cache(tmp.path()));

    assert_eq!(processors.len(), 2, "{processors:?}");
    let room = processors
        .iter()
        .find(|p| p.name == "room")
        .expect("the ksp entry");
    assert_eq!(room.kind, ProcessorKind::Ksp);
    assert_eq!(room.group, "androidx.room");
    assert_eq!(room.artifact, "room-compiler");
    assert_eq!(room.version, "2.6.1");

    let dagger = processors
        .iter()
        .find(|p| p.name == "dagger")
        .expect("the kapt entry");
    assert_eq!(
        dagger.kind,
        ProcessorKind::Kapt,
        "the section decides the kind, and running a KAPT processor through \
         KSP produces nothing"
    );
}

#[test]
fn a_detailed_processor_declaration_is_detected() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let m = manifest(
        "\n[ksp.codegen]\ngroup = \"com.example\"\n\
         artifact = \"codegen-ksp\"\nversion = \"1.0.0\"\n",
    );

    let processors = detect_processors(&m, &cache(tmp.path()));

    assert_eq!(processors.len(), 1);
    assert_eq!(processors[0].artifact, "codegen-ksp");
    assert_eq!(processors[0].version, "1.0.0");
}

#[test]
fn a_malformed_short_declaration_is_skipped() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let m = manifest("\n[ksp]\nbroken = \"not-a-coordinate\"\n");

    assert!(
        detect_processors(&m, &cache(tmp.path())).is_empty(),
        "a coordinate with fewer than three parts names no artifact to fetch"
    );
}

#[test]
fn a_catalog_processor_reference_is_skipped() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let m = manifest(
        "\n[catalog.libraries.room]\ngroup = \"androidx.room\"\n\
         artifact = \"room-compiler\"\nversion = \"2.6.1\"\n\
         \n[ksp]\nroom = { catalog = \"room\" }\n",
    );

    assert!(
        detect_processors(&m, &cache(tmp.path())).is_empty(),
        "processor detection does not resolve catalog references, so one here \
         is skipped rather than guessed at"
    );
}

#[test]
fn a_manifest_with_no_processor_sections_detects_none() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");

    assert!(detect_processors(&manifest(""), &cache(tmp.path())).is_empty());
}

// -- ensure_maven_jar ------------------------------------------------------

#[tokio::test]
async fn a_cached_jar_is_returned_without_a_download() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache(tmp.path());
    let seeded = seed_jar(&cache, "com.example", "lib", "1.0.0");

    let found = ensure_maven_jar(&cache, "com.example", "lib", "1.0.0")
        .await
        .expect("a cached JAR needs no network");

    assert_eq!(
        found.as_deref(),
        Some(seeded.as_path()),
        "the cache hit is what keeps a build offline once it has run once"
    );
}

// -- KSP version classification -------------------------------------------

#[test]
fn a_two_part_version_is_ksp1_and_a_plain_one_is_ksp2() {
    assert!(
        !is_ksp2(KSP1_VERSION),
        "a `kotlin-ksp` compound version is a KSP1 release"
    );
    assert!(is_ksp2("2.3.6"), "KSP2 versions track Kotlin from 2.3");
    assert!(
        !is_ksp2("2.2.0"),
        "below 2.3 there is no KSP2 release to use"
    );
}

#[test]
fn the_ksp_version_falls_back_to_the_kotlin_version() {
    assert_eq!(
        resolve_ksp_version(&manifest("")),
        "2.3.0",
        "with no ksp-version declared, the compiler version is the best guess"
    );
    assert_eq!(
        resolve_ksp_version(&Manifest::parse_toml(
            "[package]\nname = \"d\"\nversion = \"0.1.0\"\nkotlin = \"2.3.0\"\nksp-version = \"2.3.6\"\n"
        ).unwrap()),
        "2.3.6",
        "an explicit ksp-version wins"
    );
}

// -- KSP1 toolchain resolution --------------------------------------------

#[tokio::test]
async fn a_cached_ksp1_toolchain_resolves_to_its_two_jars() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache(tmp.path());
    let cmdline = seed_jar(&cache, KSP_GROUP, "symbol-processing-cmdline", KSP1_VERSION);
    let api = seed_jar(&cache, KSP_GROUP, "symbol-processing-api", KSP1_VERSION);

    let toolchain = ensure_ksp_toolchain(&cache, KSP1_VERSION)
        .await
        .expect("both JARs are cached, so nothing is downloaded")
        .expect("a complete KSP1 toolchain");

    match toolchain {
        KspToolchain::Ksp1 {
            cmdline_jar,
            api_jar,
        } => {
            assert_eq!(cmdline_jar, cmdline);
            assert_eq!(
                api_jar, api,
                "KSP1 runs as a kotlinc plugin, and needs both the command-line \
                 driver and the API on the plugin classpath"
            );
        }
        other => panic!("a two-part version should resolve to KSP1, got {other:?}"),
    }
}

#[tokio::test]
async fn ksp1_arguments_name_the_plugin_and_the_processor() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache(tmp.path());
    seed_jar(&cache, KSP_GROUP, "symbol-processing-cmdline", KSP1_VERSION);
    seed_jar(&cache, KSP_GROUP, "symbol-processing-api", KSP1_VERSION);
    let processor_jar = seed_jar(&cache, "com.example", "codegen-ksp", "1.0.0");

    let toolchain = ensure_ksp_toolchain(&cache, KSP1_VERSION)
        .await
        .expect("cached")
        .expect("a complete toolchain");

    let processors = vec![plugins::ProcessorInfo {
        name: "codegen".into(),
        group: "com.example".into(),
        artifact: "codegen-ksp".into(),
        version: "1.0.0".into(),
        kind: ProcessorKind::Ksp,
    }];
    let mut options = BTreeMap::new();
    options.insert("KOIN_DEFAULT_MODULE".to_string(), "false".to_string());

    let args = plugins::build_ksp1_args(
        &processors,
        &cache,
        &toolchain,
        std::slice::from_ref(&processor_jar),
        &tmp.path().join("generated"),
        tmp.path(),
        &options,
    );

    let joined = args.join(" ");
    assert!(
        joined.contains("-Xplugin="),
        "KSP1 is loaded as a compiler plugin: {joined}"
    );
    assert!(
        joined.contains("symbol-processing-cmdline"),
        "the plugin JAR has to be the one just resolved: {joined}"
    );
    assert!(
        joined.contains("KOIN_DEFAULT_MODULE=false"),
        "`[ksp-options]` entries are passed through to the processor: {joined}"
    );
}

#[tokio::test]
async fn ksp1_arguments_are_empty_for_a_ksp2_toolchain() {
    let tmp = tempfile::tempdir().expect("a temp dir is available");
    let cache = cache(tmp.path());

    let toolchain = KspToolchain::Ksp2 {
        aa_jar: PathBuf::from("aa.jar"),
        api_jar: PathBuf::from("api.jar"),
        common_deps_jar: PathBuf::from("common.jar"),
        coroutines_jar: PathBuf::from("coroutines.jar"),
    };

    let args = plugins::build_ksp1_args(
        &[],
        &cache,
        &toolchain,
        &[],
        &tmp.path().join("generated"),
        tmp.path(),
        &BTreeMap::new(),
    );

    assert!(
        args.is_empty(),
        "KSP2 is invoked as a separate process, not through -Xplugin, so \
         building KSP1 arguments for it would produce a broken kotlinc call"
    );
}
