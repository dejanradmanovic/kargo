//! `config::Global` defaults and TOML parsing.

use kargo_core::config::{self, dirs_path};

#[test]
fn global_config_default_jobs_nonzero() {
    let config = config::Global::default();
    assert!(config.build.jobs > 0, "jobs should be > 0");
}

#[test]
fn global_config_default_no_target() {
    let config = config::Global::default();
    assert!(config.build.default_target.is_none());
}

#[test]
fn global_config_default_cache_dir() {
    let config = config::Global::default();

    assert_eq!(config.cache.dir, None, "`[cache] dir` is a setting, not a default");
    assert!(
        config.cache.dir_path().ends_with("build-cache"),
        "unset, the build cache is `build-cache` under the Kargo home: {}",
        config.cache.dir_path().display()
    );
}

/// The `[cache]` table of a `config.toml` that sets only `dir`.
fn cache_dir(dir: &str) -> config::Cache {
    let config: config::Global =
        toml::from_str(&format!("[cache]\ndir = {dir:?}\n")).expect("the fixture config is valid TOML");
    config.cache
}

#[test]
fn a_configured_cache_dir_is_used_as_given() {
    assert_eq!(
        cache_dir("/mnt/big/build-cache").dir_path(),
        std::path::Path::new("/mnt/big/build-cache"),
        "an absolute dir is the cache root, untouched"
    );
}

#[test]
fn a_leading_tilde_in_the_cache_dir_is_expanded() {
    let resolved = cache_dir("~/caches/kargo").dir_path();

    assert!(
        !resolved.starts_with("~"),
        "a literal `~` directory is not what the user asked for: {}",
        resolved.display()
    );
    assert!(
        resolved.ends_with(std::path::Path::new("caches").join("kargo")),
        "the path below the `~` has to survive expansion: {}",
        resolved.display()
    );
    assert!(
        resolved.is_absolute(),
        "an expanded `~` leaves an absolute path, or the cache lands wherever kargo was run: {}",
        resolved.display()
    );
}

#[test]
fn a_tilde_that_is_not_a_leading_component_is_a_filename() {
    assert_eq!(
        cache_dir("/srv/cache~1").dir_path(),
        std::path::Path::new("/srv/cache~1"),
        "`~` is a legal filename character away from the front of a path"
    );
}

#[test]
fn global_config_auto_download_defaults_true_from_toml() {
    // When deserialized from an empty TOML, serde's default function kicks in
    let config: config::Global = toml::from_str("").unwrap();
    assert!(config.toolchain.auto_download);
}

#[test]
fn global_config_default_empty_repos() {
    let config = config::Global::default();
    assert!(config.repositories.is_empty());
}

#[test]
fn dirs_path_contains_kargo() {
    let path = dirs_path();
    assert!(path.ends_with(".kargo"));
}

#[test]
fn global_config_parse_from_toml() {
    let toml = r#"
[build]
jobs = 4
default-target = "jvm"

[cache]
dir = "/custom/cache"
max-size = "5GB"

[toolchain]
auto-download = false
jdk = "/usr/lib/jvm/java-21"
"#;
    let config: config::Global = toml::from_str(toml).unwrap();
    assert_eq!(config.build.jobs, 4);
    assert_eq!(config.build.default_target.as_deref(), Some("jvm"));
    assert_eq!(config.cache.dir.as_deref(), Some("/custom/cache"));
    assert_eq!(config.cache.max_size.as_deref(), Some("5GB"));
    assert!(!config.toolchain.auto_download);
    assert_eq!(config.toolchain.jdk.as_deref(), Some("/usr/lib/jvm/java-21"));
}

#[test]
fn the_compiler_backend_defaults_to_build_tools() {
    let config: config::Global = toml::from_str("").unwrap();

    assert_eq!(
        config.build.compiler_backend,
        config::CompilerBackend::BuildTools,
        "incremental compilation is the default; a build it cannot serve falls back to the CLI \
         rather than having to be opted into"
    );
}

#[test]
fn the_cli_backend_can_be_asked_for_by_name() {
    let config: config::Global = toml::from_str("[build]\ncompiler-backend = \"cli\"\n").unwrap();

    assert_eq!(
        config.build.compiler_backend,
        config::CompilerBackend::Cli,
        "the old behaviour stays reachable, since it is what a user turns to by hand"
    );
}

#[test]
fn the_compiler_backend_is_read_from_the_build_table() {
    let config: config::Global = toml::from_str("[build]\ncompiler-backend = \"build-tools\"\n").unwrap();

    assert_eq!(
        config.build.compiler_backend,
        config::CompilerBackend::BuildTools,
        "the key is kebab-case in TOML, like every other one"
    );
}

#[test]
fn an_unknown_compiler_backend_is_a_parse_error() {
    let parsed: Result<config::Global, _> = toml::from_str("[build]\ncompiler-backend = \"gradle\"\n");

    assert!(
        parsed.is_err(),
        "a misspelled backend has to be reported, not silently read as the default"
    );
}

#[test]
fn the_cache_writes_unless_told_not_to() {
    let default: config::Global = toml::from_str("").unwrap();
    assert_eq!(
        default.cache.write, None,
        "absent means the build stores its output, which is what every cache before this          key did"
    );

    let off: config::Global = toml::from_str(
        "[cache]
write = false
",
    )
    .unwrap();
    assert_eq!(
        off.cache.write,
        Some(false),
        "`write = false` is how a machine that never returns to an earlier state stops          paying for entries it will not read"
    );
}
