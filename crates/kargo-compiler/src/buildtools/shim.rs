//! Building the JVM shim that calls the Build Tools API.
//!
//! The API is Java, so something on the JVM has to call it. Rather than ship a
//! prebuilt jar -- which would need a JVM build step in CI and a release
//! artifact per Kotlin version -- Kargo carries the shim's source and compiles
//! it with the JDK it already manages, once per (shim, api jar) pair.

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;

/// The shim's source, compiled at need. See the file for what it does.
const SOURCE: &str = include_str!("../../shim/KargoCompile.java");

/// The class the shim's `main` lives on.
pub const MAIN_CLASS: &str = "KargoCompile";

/// How the source is turned into classes: `javac`, or in a test a stand-in.
///
/// A function rather than a direct call so the bookkeeping around it -- which
/// pair has been built, what a compiler that produced nothing means -- can be
/// tested without a JDK.
type Javac = fn(&Path, &Path, &Path, &Path) -> miette::Result<()>;

/// The compiled shim's class directory, building it if this pair has not been
/// built before.
pub fn ensure(jdk_home: &Path, api_jar: &Path) -> miette::Result<PathBuf> {
    let javac = kargo_toolchain::sdk::jdk_tool(jdk_home, "javac");
    ensure_in(&kargo_util::dirs_path().join("shims"), &javac, api_jar, compile)
}

/// [`ensure`] under a given shims root, with a given compiler.
///
/// Keyed by the source and the api jar together: a Kargo upgrade that edits
/// the shim and a project that moves to another Kotlin version both have to
/// get a freshly compiled one, and neither can be noticed from a file name.
fn ensure_in(root: &Path, javac: &Path, api_jar: &Path, compile: Javac) -> miette::Result<PathBuf> {
    let dir = root.join(key(api_jar));
    let marker = dir.join(format!("{MAIN_CLASS}.class"));
    if marker.is_file() {
        return Ok(dir);
    }

    // Before anything is written: a JDK with no javac cannot build the shim,
    // and leaving a half-populated directory behind would make the next run
    // look like it had one.
    if !javac.is_file() {
        return Err(KargoError::Toolchain {
            message: format!(
                "no javac at {}, so the build-tools shim cannot be built",
                javac.display()
            ),
        }
        .into());
    }

    std::fs::create_dir_all(&dir).map_err(KargoError::Io)?;
    let source_file = dir.join(format!("{MAIN_CLASS}.java"));
    std::fs::write(&source_file, SOURCE).map_err(KargoError::Io)?;

    compile(javac, api_jar, &dir, &source_file)?;

    if !marker.is_file() {
        return Err(KargoError::Compilation {
            message: format!("javac reported success but wrote no {MAIN_CLASS}.class"),
        }
        .into());
    }
    Ok(dir)
}

/// The directory name for one (shim source, api jar) pair.
fn key(api_jar: &Path) -> String {
    let mut digest = kargo_util::hash::sha256_bytes(SOURCE.as_bytes());
    digest.truncate(16);
    let api = api_jar
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    format!("{api}-{digest}")
}

/// The `javac` arguments that compile the shim into `dir`.
fn javac_args(api_jar: &Path, dir: &Path, source_file: &Path) -> Vec<String> {
    vec![
        // The api jar is Kotlin, and javac warns about Kotlin annotations it
        // cannot resolve. They are not this build's problem.
        "-nowarn".to_string(),
        "-classpath".to_string(),
        api_jar.to_string_lossy().to_string(),
        "-d".to_string(),
        dir.to_string_lossy().to_string(),
        source_file.to_string_lossy().to_string(),
    ]
}

fn compile(javac: &Path, api_jar: &Path, dir: &Path, source_file: &Path) -> miette::Result<()> {
    let mut cmd = kargo_util::process::CommandBuilder::new(javac.to_string_lossy().to_string());
    for arg in javac_args(api_jar, dir, source_file) {
        cmd = cmd.arg(arg);
    }

    let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
        program: "javac".to_string(),
        message: e.to_string(),
    })?;

    if output.status.success() {
        return Ok(());
    }
    Err(failed(&String::from_utf8_lossy(&output.stderr)).into())
}

/// What a `javac` that would not compile the shim is reported as.
fn failed(stderr: &str) -> KargoError {
    KargoError::Compilation {
        message: format!("javac could not build the build-tools shim: {}", stderr.trim()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `javac` stand-in that writes the class file, as a real one would.
    fn writes_the_class(_javac: &Path, _api: &Path, dir: &Path, _source: &Path) -> miette::Result<()> {
        std::fs::write(dir.join(format!("{MAIN_CLASS}.class")), b"bytecode").map_err(KargoError::Io)?;
        Ok(())
    }

    /// One that succeeds and writes nothing, which is what the marker check
    /// exists for.
    fn writes_nothing(_javac: &Path, _api: &Path, _dir: &Path, _source: &Path) -> miette::Result<()> {
        Ok(())
    }

    fn refuses(_javac: &Path, _api: &Path, _dir: &Path, _source: &Path) -> miette::Result<()> {
        Err(failed("Foo.java:1: error: no").into())
    }

    /// A path that exists, standing in for an installed `javac`.
    fn javac(root: &Path) -> PathBuf {
        let path = root.join("javac");
        std::fs::write(&path, b"#!/bin/sh").expect("the temp dir is writable");
        path
    }

    #[test]
    fn the_shim_source_is_embedded() {
        assert!(
            SOURCE.contains(&format!("class {MAIN_CLASS}")),
            "the class javac is asked to produce has to be the one the source declares"
        );
    }

    #[test]
    fn building_the_shim_leaves_the_source_beside_its_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path().join("shims");

        let dir = ensure_in(&root, &javac(tmp.path()), Path::new("api.jar"), writes_the_class)
            .expect("the stand-in compiler writes the class");

        assert!(dir.starts_with(&root), "the shim is cached under the shims root");
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{MAIN_CLASS}.java"))).ok(),
            Some(SOURCE.to_string()),
            "javac is given a file, so the embedded source has to be written out first"
        );
    }

    #[test]
    fn a_shim_already_built_is_not_built_again() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path().join("shims");
        let javac = javac(tmp.path());
        let first = ensure_in(&root, &javac, Path::new("api.jar"), writes_the_class).expect("the first build runs");

        // A compiler that would fail if it ran at all: reaching it would mean
        // every build paid for javac again.
        let second = ensure_in(&root, &javac, Path::new("api.jar"), refuses).expect("the class file is already there");

        assert_eq!(first, second, "the same pair resolves to the same directory");
    }

    #[test]
    fn a_compiler_that_writes_no_class_is_not_taken_at_its_word() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let err = ensure_in(
            &tmp.path().join("shims"),
            &javac(tmp.path()),
            Path::new("api.jar"),
            writes_nothing,
        )
        .expect_err("there would be nothing to run");

        assert!(
            format!("{err:?}").contains("wrote no"),
            "an empty directory would be handed to java as a classpath and fail there: {err:?}"
        );
    }

    #[test]
    fn a_compiler_failure_is_passed_through() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let err = ensure_in(
            &tmp.path().join("shims"),
            &javac(tmp.path()),
            Path::new("api.jar"),
            refuses,
        )
        .expect_err("the compiler refused");

        assert!(
            format!("{err:?}").contains("javac"),
            "what javac said is the only clue to an API that moved: {err:?}"
        );
    }

    #[test]
    fn a_jdk_without_javac_is_reported_before_anything_is_written() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let root = tmp.path().join("shims");

        let err = ensure_in(
            &root,
            &tmp.path().join("no-such-javac"),
            Path::new("api.jar"),
            writes_the_class,
        )
        .expect_err("there is no javac at that path");

        assert!(
            format!("{err:?}").contains("javac"),
            "the message has to name what is missing: {err:?}"
        );
        assert!(
            !root.exists(),
            "a half-populated directory would make the next build think the shim was there"
        );
    }

    #[test]
    fn the_key_changes_with_the_api_jar() {
        assert_ne!(
            key(Path::new("kotlin-build-tools-api-2.3.0.jar")),
            key(Path::new("kotlin-build-tools-api-2.4.21.jar")),
            "a shim compiled against one API version cannot be assumed to run against another"
        );
    }

    #[test]
    fn the_key_is_stable_for_one_api_jar() {
        assert_eq!(
            key(Path::new("/cache/kotlin-build-tools-api-2.4.21.jar")),
            key(Path::new("/elsewhere/kotlin-build-tools-api-2.4.21.jar")),
            "the cache directory is not an input, or every cache move recompiles the shim"
        );
    }

    #[test]
    fn an_api_jar_with_no_file_name_still_keys_to_something() {
        assert!(
            !key(Path::new("/")).is_empty(),
            "the key is a directory name, so it cannot be empty whatever the path was"
        );
    }

    #[test]
    fn the_javac_arguments_put_the_api_on_the_classpath_and_name_the_output() {
        let args = javac_args(Path::new("/c/api.jar"), Path::new("/out"), Path::new("/out/K.java"));

        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-classpath" && pair[1] == "/c/api.jar"),
            "the shim calls the API, so it cannot compile without it: {args:?}"
        );
        assert!(
            args.windows(2).any(|pair| pair[0] == "-d" && pair[1] == "/out"),
            "the classes have to land where the key says they are: {args:?}"
        );
        assert_eq!(
            args.last().map(String::as_str),
            Some("/out/K.java"),
            "the source file comes last, after the options"
        );
    }

    #[test]
    fn a_compiler_failure_quotes_what_it_said() {
        let err = failed("  KargoCompile.java:70: error: cannot find symbol  ");

        assert!(
            format!("{err}").contains("cannot find symbol"),
            "that line is how an API change is diagnosed: {err}"
        );
    }
}
