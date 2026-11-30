//! The build environment exported to the compiler: package variables, version splitting,
//! variants and build config.

use std::path::Path;

use kargo_compiler::env::{BuildEnv, BuildFacts};
use kargo_core::manifest::Manifest;

fn manifest(body: &str) -> Manifest {
    Manifest::parse_toml(&format!(
        "[package]\nname = \"demo\"\nversion = \"1.2.3\"\nkotlin = \"2.3.0\"\n{body}"
    ))
    .expect("the test manifest is valid TOML")
}

fn env_for(manifest: &Manifest) -> BuildEnv {
    BuildEnv::new(&BuildFacts {
        manifest,
        project_root: Path::new("/project"),
        build_dir: Path::new("/project/build/jvm/dev"),
        target_name: "jvm",
        profile: "dev",
        kotlin_version: "2.3.0",
        toolchain_dir: Path::new("/toolchains/2.3.0"),
        jobs: 4,
    })
}

/// The value of `key`, for an assertion that reads as one line.
fn var(env: &BuildEnv, key: &str) -> Option<String> {
    env.vars.get(key).cloned()
}

#[test]
fn the_package_and_build_context_are_always_exported() {
    let env = env_for(&manifest(""));

    for (key, expected) in [
        ("KARGO_PKG_NAME", "demo"),
        ("KARGO_PKG_VERSION", "1.2.3"),
        ("KARGO_TARGET", "jvm"),
        ("KARGO_PROFILE", "dev"),
        ("KARGO_KOTLIN_VERSION", "2.3.0"),
        ("KARGO_JOBS", "4"),
    ] {
        assert_eq!(
            var(&env, key).as_deref(),
            Some(expected),
            "{key} is part of the documented build environment"
        );
    }
    assert!(var(&env, "KARGO_MANIFEST_DIR").is_some());
    assert!(var(&env, "KARGO_BUILD_DIR").is_some());
    assert!(var(&env, "KARGO_TOOLCHAIN_DIR").is_some());
}

#[test]
fn the_version_is_split_into_its_parts() {
    let env = env_for(&manifest(""));

    assert_eq!(var(&env, "KARGO_PKG_VERSION_MAJOR").as_deref(), Some("1"));
    assert_eq!(var(&env, "KARGO_PKG_VERSION_MINOR").as_deref(), Some("2"));
    assert_eq!(var(&env, "KARGO_PKG_VERSION_PATCH").as_deref(), Some("3"));
}

#[test]
fn a_version_with_a_prerelease_suffix_keeps_it_in_the_patch() {
    let mut m = manifest("");
    m.package.version = "2.0.0-beta1".into();

    let env = env_for(&m);

    assert_eq!(var(&env, "KARGO_PKG_VERSION_MAJOR").as_deref(), Some("2"));
    assert_eq!(
        var(&env, "KARGO_PKG_VERSION_PATCH").as_deref(),
        Some("0-beta1"),
        "the split is textual, so the suffix travels with the patch segment"
    );
}

#[test]
fn a_two_segment_version_exports_no_minor_or_patch() {
    let mut m = manifest("");
    m.package.version = "1.2".into();

    let env = env_for(&m);

    assert_eq!(var(&env, "KARGO_PKG_VERSION_MAJOR").as_deref(), Some("1"));
    assert!(
        var(&env, "KARGO_PKG_VERSION_MINOR").is_none(),
        "exporting an empty minor would be worse than exporting none"
    );
    assert!(var(&env, "KARGO_PKG_VERSION_PATCH").is_none());
}

#[test]
fn a_single_segment_version_exports_no_parts_at_all() {
    let mut m = manifest("");
    m.package.version = "7".into();

    let env = env_for(&m);

    assert_eq!(var(&env, "KARGO_PKG_VERSION").as_deref(), Some("7"));
    assert!(var(&env, "KARGO_PKG_VERSION_MAJOR").is_none());
}

#[test]
fn the_optional_metadata_is_exported_only_when_set() {
    let bare = env_for(&manifest(""));

    for key in ["KARGO_PKG_DESCRIPTION", "KARGO_PKG_AUTHORS", "KARGO_PKG_REPOSITORY"] {
        assert!(
            var(&bare, key).is_none(),
            "{key} must be absent rather than empty when the manifest omits it"
        );
    }

    let full = env_for(&manifest(
        "description = \"a demo\"\nauthors = [\"Ada\", \"Grace\"]\nrepository = \"https://example.test/repo\"\n",
    ));

    assert_eq!(var(&full, "KARGO_PKG_DESCRIPTION").as_deref(), Some("a demo"));
    assert_eq!(
        var(&full, "KARGO_PKG_AUTHORS").as_deref(),
        Some("Ada, Grace"),
        "several authors are joined into one value"
    );
    assert_eq!(
        var(&full, "KARGO_PKG_REPOSITORY").as_deref(),
        Some("https://example.test/repo")
    );
}

#[test]
fn build_dir_is_kept_as_a_path_for_the_argfile() {
    let env = env_for(&manifest(""));

    assert_eq!(
        env.build_dir(),
        Path::new("/project/build/jvm/dev"),
        "a compiler backend writes its argfile here, so it cannot be only a var"
    );
}

#[test]
fn set_variant_exports_the_variant_and_one_var_per_dimension() {
    let mut env = env_for(&manifest(""));

    env.set_variant(
        "paidDebug",
        &[
            ("tier".to_string(), "paid".to_string()),
            ("env".to_string(), "staging".to_string()),
        ],
    );

    assert_eq!(var(&env, "KARGO_VARIANT").as_deref(), Some("paidDebug"));
    assert_eq!(
        var(&env, "KARGO_FLAVOR_TIER").as_deref(),
        Some("paid"),
        "the dimension name is upper-cased into the variable name"
    );
    assert_eq!(var(&env, "KARGO_FLAVOR_ENV").as_deref(), Some("staging"));
}

#[test]
fn set_variant_with_no_dimensions_still_names_the_variant() {
    let mut env = env_for(&manifest(""));

    env.set_variant("release", &[]);

    assert_eq!(var(&env, "KARGO_VARIANT").as_deref(), Some("release"));
}

#[test]
fn set_build_config_prefixes_each_entry() {
    let mut env = env_for(&manifest(""));

    env.set_build_config(&[
        ("API_URL".to_string(), "https://example.test".to_string()),
        ("DEBUG".to_string(), "true".to_string()),
    ]);

    assert_eq!(
        var(&env, "KARGO_BUILD_CONFIG_API_URL").as_deref(),
        Some("https://example.test")
    );
    assert_eq!(var(&env, "KARGO_BUILD_CONFIG_DEBUG").as_deref(), Some("true"));
}

#[test]
fn a_later_setter_overwrites_an_earlier_value() {
    let mut env = env_for(&manifest(""));

    env.set_build_config(&[("FLAG".to_string(), "first".to_string())]);
    env.set_build_config(&[("FLAG".to_string(), "second".to_string())]);

    assert_eq!(
        var(&env, "KARGO_BUILD_CONFIG_FLAG").as_deref(),
        Some("second"),
        "a variant applied over the defaults has to win"
    );
}

#[test]
fn the_cache_dir_is_the_projects_dependency_cache() {
    assert_eq!(
        BuildEnv::cache_dir(Path::new("/project")),
        Path::new("/project").join(".kargo").join("dependencies"),
        "dependencies are cached per project, not in build/"
    );
}
