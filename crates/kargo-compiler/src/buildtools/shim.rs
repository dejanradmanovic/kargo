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

/// The compiled shim's class directory, building it if this pair has not been
/// built before.
///
/// Keyed by the source and the api jar together: a Kargo upgrade that edits
/// the shim and a project that moves to another Kotlin version both have to
/// get a freshly compiled one, and neither can be noticed from a file name.
pub fn ensure(jdk_home: &Path, api_jar: &Path) -> miette::Result<PathBuf> {
    let dir = kargo_util::dirs_path().join("shims").join(key(api_jar));
    let marker = dir.join(format!("{MAIN_CLASS}.class"));
    if marker.is_file() {
        return Ok(dir);
    }

    // Before anything is written: a JDK with no javac cannot build the shim,
    // and leaving a half-populated directory behind would make the next run
    // look like it had one.
    let javac = kargo_toolchain::sdk::jdk_tool(jdk_home, "javac");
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

    compile(&javac, api_jar, &dir, &source_file)?;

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

fn compile(javac: &Path, api_jar: &Path, dir: &Path, source_file: &Path) -> miette::Result<()> {
    let output = kargo_util::process::CommandBuilder::new(javac.to_string_lossy().to_string())
        // The api jar is Kotlin, and javac warns about Kotlin's annotations it
        // cannot resolve. They are not this build's problem.
        .arg("-nowarn")
        .arg("-classpath")
        .arg(api_jar.to_string_lossy().to_string())
        .arg("-d")
        .arg(dir.to_string_lossy().to_string())
        .arg(source_file.to_string_lossy().to_string())
        .exec()
        .map_err(|e| KargoError::ProcessSpawn {
            program: "javac".to_string(),
            message: e.to_string(),
        })?;

    if output.status.success() {
        return Ok(());
    }

    Err(KargoError::Compilation {
        message: format!(
            "javac could not build the build-tools shim: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shim_source_is_embedded() {
        assert!(
            SOURCE.contains(&format!("class {MAIN_CLASS}")),
            "the class javac is asked to produce has to be the one the source declares"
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
    fn a_jdk_without_javac_is_reported_rather_than_spawned() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let err = ensure(tmp.path(), Path::new("api.jar")).expect_err("there is no javac in an empty directory");

        assert!(
            format!("{err:?}").contains("javac"),
            "the message has to name what is missing: {err:?}"
        );
    }
}
