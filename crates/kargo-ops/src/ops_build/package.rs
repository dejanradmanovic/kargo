//! Phase 3 of the build: copy resources beside the classes and package both
//! into a jar.

use std::path::{Path, PathBuf};

use kargo_util::errors::KargoError;
use kargo_util::ui;

use super::progress;
use super::Phase;

/// Stage the resources and, when there is fresh output to package, build the
/// jar. A build that compiled nothing keeps the jar it already has.
pub(super) fn package_output(phase: Phase<'_>, compiled: bool) -> miette::Result<Option<PathBuf>> {
    let ctx = phase.ctx;
    let resource_dirs: Vec<PathBuf> = ctx
        .discovered
        .main_sources
        .iter()
        .flat_map(|ss| ss.resource_dirs.clone())
        .collect();
    copy_resources(&resource_dirs, &ctx.resources_dir);

    // One name for both exits below: a build that compiled nothing reports the
    // jar a compiling one would have written.
    let jar = format!("{}-{}.jar", ctx.manifest.package.name, ctx.manifest.package.version);
    let output_dir = ctx.build_dir.join("output");
    let jar_path = output_dir.join(&jar);

    if !compiled {
        return Ok(jar_path.is_file().then_some(jar_path));
    }

    std::fs::create_dir_all(&output_dir).map_err(KargoError::Io)?;
    // `jar` is a JVM launch over every class the compile produced, which is
    // long enough to be worth attributing (kargo#191).
    progress::during(phase, &format!("Packaging {jar}..."), || {
        package_jar(&Jar {
            jdk_home: &ctx.preflight.jdk.home,
            classes_dir: &ctx.classes_dir,
            resources_dir: &ctx.resources_dir,
            jar_path: &jar_path,
            main_class: ctx.manifest.package.main_class.as_deref(),
        })
    })
}

pub(super) fn copy_resources(resource_dirs: &[PathBuf], target: &Path) {
    for dir in resource_dirs {
        if !dir.is_dir() {
            continue;
        }
        copy_dir_contents(dir, target);
    }
}

pub(super) fn copy_dir_contents(src: &Path, dst: &Path) {
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let dest = dst.join(entry.file_name());
        if path.is_dir() {
            if let Err(e) = std::fs::create_dir_all(&dest) {
                tracing::warn!("Failed to create directory {}: {e}", dest.display());
            }
            copy_dir_contents(&path, &dest);
        } else if let Err(e) = std::fs::copy(&path, &dest) {
            tracing::warn!("Failed to copy {} to {}: {e}", path.display(), dest.display());
        }
    }
}

/// What goes into a jar, and where it goes.
pub(super) struct Jar<'a> {
    pub(super) jdk_home: &'a Path,
    pub(super) classes_dir: &'a Path,
    pub(super) resources_dir: &'a Path,
    pub(super) jar_path: &'a Path,
    /// Written to the manifest as `Main-Class`, making the jar executable.
    pub(super) main_class: Option<&'a str>,
}

/// Package compiled classes and resources into a JAR using `jar` from the JDK.
pub(super) fn package_jar(jar: &Jar<'_>) -> miette::Result<Option<PathBuf>> {
    let Jar {
        jdk_home,
        classes_dir,
        resources_dir,
        jar_path,
        main_class,
    } = *jar;

    let jar_bin = kargo_toolchain::sdk::jdk_tool(jdk_home, "jar");
    if !jar_bin.is_file() {
        return Ok(None);
    }

    let has_classes = classes_dir.is_dir()
        && std::fs::read_dir(classes_dir)
            .map(|rd| rd.flatten().next().is_some())
            .unwrap_or(false);
    if !has_classes {
        return Ok(None);
    }

    let mut args = vec!["cf".to_string(), jar_path.to_string_lossy().to_string()];

    if let Some(mc) = main_class {
        args[0] = "cfe".to_string();
        args.insert(2, mc.to_string());
    }

    args.push("-C".into());
    args.push(classes_dir.to_string_lossy().to_string());
    args.push(".".into());

    if resources_dir.is_dir()
        && std::fs::read_dir(resources_dir)
            .map(|rd| rd.flatten().next().is_some())
            .unwrap_or(false)
    {
        args.push("-C".into());
        args.push(resources_dir.to_string_lossy().to_string());
        args.push(".".into());
    }

    let cmd = kargo_util::process::CommandBuilder::new(jar_bin.to_string_lossy().to_string())
        .args(args)
        .env("JAVA_HOME", jdk_home.to_string_lossy().to_string());

    let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
        program: "jar".to_string(),
        message: e.to_string(),
    })?;

    if output.status.success() {
        Ok(Some(jar_path.to_path_buf()))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        ui::status_warn("Warning", &format!("JAR packaging failed: {stderr}"));
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops_build::tests::fixture;

    #[test]
    fn packaging_a_compiled_build_declines_without_the_jdks_jar_tool() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        write(&ctx.classes_dir.join("Main.class"), "");

        let jar = package_output(fixture::phase(&ctx, &cache, &opts), true)
            .expect("a missing jar tool is reported as `no jar`, not an error");

        assert!(
            jar.is_none(),
            "there is no JDK under the temp dir, so there is nothing to package with"
        );
        assert!(
            ctx.build_dir.join("output").is_dir(),
            "the output directory is created before packaging is attempted"
        );
    }

    #[test]
    fn packaging_names_the_jar_after_the_package_and_version() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let expected = ctx.build_dir.join("output").join("demo-0.1.0.jar");
        write(&expected, "jar");

        assert_eq!(
            package_output(fixture::phase(&ctx, &cache, &opts), false).expect("nothing to package is not a failure"),
            Some(expected),
            "the name is what `kargo run` looks for, so it has to follow the manifest"
        );
    }

    #[test]
    fn packaging_an_uncompiled_build_reports_no_jar_rather_than_failing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();

        let jar =
            package_output(fixture::phase(&ctx, &cache, &opts), false).expect("nothing to package is not a failure");

        assert!(
            jar.is_none(),
            "an up-to-date build with no previous jar has no artifact to report"
        );
    }

    #[test]
    fn packaging_an_uncompiled_build_finds_the_jar_a_previous_build_left() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let existing = ctx.build_dir.join("output").join("demo-0.1.0.jar");
        write(&existing, "jar");

        let jar =
            package_output(fixture::phase(&ctx, &cache, &opts), false).expect("nothing to package is not a failure");

        assert_eq!(
            jar,
            Some(existing),
            "a skipped build still has an output, or `kargo run` would not find one"
        );
    }

    #[test]
    fn packaging_copies_the_resources_beside_the_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let mut ctx = fixture::context(tmp.path(), fixture::manifest(""));
        let cache = kargo_maven::cache::LocalCache::new(tmp.path());
        let opts = crate::ops_build::BuildOptions::default();
        let resource_root = tmp.path().join("src").join("main").join("resources");
        write(&resource_root.join("app.properties"), "k=v");
        ctx.discovered.main_sources = vec![kargo_core::source_set::SourceSet {
            name: "main".into(),
            kotlin_dirs: vec![],
            resource_dirs: vec![resource_root],
            depends_on: std::collections::BTreeSet::new(),
        }];

        package_output(fixture::phase(&ctx, &cache, &opts), false).expect("nothing to package is not a failure");

        assert!(
            ctx.resources_dir.join("app.properties").is_file(),
            "a resource that never reaches the output directory never reaches the jar"
        );
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    #[test]
    fn copy_resources_mirrors_nested_directories() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("res");
        write(&src.join("top.txt"), "top");
        write(&src.join("nested").join("deep").join("inner.txt"), "inner");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_resources(&[src], &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("top.txt")).ok(),
            Some("top".to_string()),
            "a top-level resource has to land directly in the target"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("nested").join("deep").join("inner.txt")).ok(),
            Some("inner".to_string()),
            "the directory layout under a resource root has to be preserved"
        );
    }

    #[test]
    fn copy_resources_merges_several_roots_and_skips_missing_ones() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let first = tmp.path().join("a");
        let second = tmp.path().join("b");
        write(&first.join("one.txt"), "one");
        write(&second.join("two.txt"), "two");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        // A root that does not exist is a normal case: a source set may declare
        // a resource directory the project never created.
        copy_resources(&[first, tmp.path().join("absent"), second], &dst);

        assert!(dst.join("one.txt").is_file(), "the first root was copied");
        assert!(dst.join("two.txt").is_file(), "the second root was copied");
    }

    #[test]
    fn package_jar_declines_when_the_jdk_has_no_jar_tool() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let classes = tmp.path().join("classes");
        write(&classes.join("Main.class"), "");

        let packaged = package_jar(&Jar {
            jdk_home: &tmp.path().join("fake-jdk"),
            classes_dir: &classes,
            resources_dir: &tmp.path().join("resources"),
            jar_path: &tmp.path().join("out.jar"),
            main_class: None,
        })
        .expect("a missing jar tool is reported as `no jar`, not an error");

        assert!(
            packaged.is_none(),
            "without the JDK's jar tool there is nothing to package with"
        );
    }

    #[test]
    fn package_jar_declines_when_there_are_no_classes() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let classes = tmp.path().join("classes");
        std::fs::create_dir_all(&classes).expect("the temp dir is writable");

        let packaged = package_jar(&Jar {
            jdk_home: &tmp.path().join("fake-jdk"),
            classes_dir: &classes,
            resources_dir: &tmp.path().join("resources"),
            jar_path: &tmp.path().join("out.jar"),
            main_class: Some("com.example.MainKt"),
        })
        .expect("an empty classes dir is reported as `no jar`, not an error");

        assert!(packaged.is_none(), "an empty classes directory produces no artifact");
    }

    #[test]
    fn copying_a_directory_brings_its_nested_files() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        write(&src.join("top.txt"), "top");
        write(&src.join("nested").join("deep").join("inner.txt"), "inner");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&src, &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("top.txt")).ok().as_deref(),
            Some("top")
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("nested").join("deep").join("inner.txt"))
                .ok()
                .as_deref(),
            Some("inner"),
            "resources are packaged with their directory structure, which is \
             how they are looked up on the classpath"
        );
    }

    #[test]
    fn copying_overwrites_a_file_already_at_the_destination() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        write(&src.join("config.properties"), "new");
        write(&dst.join("config.properties"), "stale");

        copy_dir_contents(&src, &dst);

        assert_eq!(
            std::fs::read_to_string(dst.join("config.properties")).ok().as_deref(),
            Some("new"),
            "a stale copy from an earlier build must not win"
        );
    }

    #[test]
    fn copying_a_directory_that_does_not_exist_is_a_no_op() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&tmp.path().join("absent"), &dst);

        assert!(
            std::fs::read_dir(&dst)
                .expect("the destination still exists")
                .next()
                .is_none(),
            "a project with no resources directory is the common case, not an error"
        );
    }

    #[test]
    fn copying_an_empty_directory_creates_nothing() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let src = tmp.path().join("resources");
        let dst = tmp.path().join("out");
        std::fs::create_dir_all(&src).expect("the temp dir is writable");
        std::fs::create_dir_all(&dst).expect("the temp dir is writable");

        copy_dir_contents(&src, &dst);

        assert!(std::fs::read_dir(&dst)
            .expect("the destination still exists")
            .next()
            .is_none());
    }
}
