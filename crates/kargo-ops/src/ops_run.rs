//! Operation: build and run the project.
//!
//! Compiles main sources via `ops_build`, then invokes `java` with the
//! compiled classpath to run the application.

use std::path::Path;

use kargo_compiler::classpath;
use kargo_util::errors::KargoError;
use kargo_util::ui;

use crate::ops_build::{self, BuildOptions};

/// Run the project after building.
pub async fn run(
    project_dir: &Path,
    target: Option<&str>,
    run_args: &[String],
    verbose: bool,
) -> miette::Result<()> {
    let build_result = ops_build::build(
        project_dir,
        &BuildOptions {
            target: target.map(String::from),
            verbose,
            quiet: true,
            ..Default::default()
        },
    )
    .await?;

    if !build_result.success {
        return Err(KargoError::Compilation {
            message: "the build failed, so there is nothing to run".into(),
        }
        .into());
    }

    let manifest = &build_result.manifest;
    let preflight = &build_result.preflight;

    let main_class = manifest
        .package
        .main_class
        .clone()
        .or_else(|| detect_main_class(project_dir))
        .ok_or(KargoError::MainClassNotFound)?;

    let cp = &build_result.classpath;
    let mut cp_parts = vec![build_result.classes_dir.to_string_lossy().to_string()];

    let resources_dir = build_result.build_dir.join("resources");
    if resources_dir.is_dir() {
        cp_parts.push(resources_dir.to_string_lossy().to_string());
    }

    let kotlin_lib = preflight.toolchain.home.join("lib");
    for jar_name in kargo_compiler::classpath::STDLIB_RUNTIME_JARS {
        let jar = kotlin_lib.join(jar_name);
        if jar.is_file() {
            cp_parts.push(jar.to_string_lossy().to_string());
        }
    }

    if !cp.compile_jars.is_empty() {
        cp_parts.push(classpath::to_classpath_string(&cp.compile_jars));
    }

    let classpath_str = cp_parts.join(if cfg!(windows) { ";" } else { ":" });
    let java_bin = kargo_toolchain::sdk::jdk_tool(&preflight.jdk.home, "java");

    ui::status("Running", &main_class);
    ui::detail(&format!("java: {}", java_bin.display()));

    let mut cmd = kargo_util::process::CommandBuilder::new(java_bin.to_string_lossy().to_string())
        .arg("-cp")
        .arg(&classpath_str)
        .arg(&main_class)
        .args(run_args.iter().cloned());

    cmd = cmd.env(
        "JAVA_HOME",
        preflight.jdk.home.to_string_lossy().to_string(),
    );

    let output = cmd.exec().map_err(|e| KargoError::ProcessSpawn {
        program: "java".to_string(),
        message: e.to_string(),
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    ui::relay_stdout(&stdout);
    ui::relay_stderr(&stderr);

    if !output.status.success() {
        let code = output.status.code().unwrap_or(1);
        return Err(KargoError::ProgramFailed { code }.into());
    }

    Ok(())
}

fn detect_main_class(project_dir: &Path) -> Option<String> {
    let src_dirs = vec![
        project_dir.join("src/main/kotlin"),
        project_dir.join("src/commonMain/kotlin"),
        project_dir.join("src/jvmMain/kotlin"),
    ];

    let files = kargo_compiler::source_set_discovery::collect_kotlin_files(&src_dirs);

    for file in &files {
        if let Ok(content) = std::fs::read_to_string(file) {
            if content.contains("fun main(") || content.contains("fun main()") {
                return derive_main_class(file, &content, project_dir);
            }
        }
    }

    None
}

fn derive_main_class(
    file: &std::path::Path,
    content: &str,
    project_dir: &std::path::Path,
) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("package ") {
            let pkg = trimmed
                .trim_start_matches("package ")
                .trim_end_matches(';')
                .trim();
            let stem = file.file_stem()?.to_string_lossy();
            return Some(format!("{pkg}.{stem}Kt"));
        }
    }

    let src_roots = [
        project_dir.join("src/main/kotlin"),
        project_dir.join("src/commonMain/kotlin"),
        project_dir.join("src/jvmMain/kotlin"),
    ];

    for root in &src_roots {
        if let Ok(rel) = file.strip_prefix(root) {
            let class = rel
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, ".");
            return Some(format!("{class}Kt"));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The default JVM main source root, assembled with the platform separator
    /// so the separator-sensitive fallback in `derive_main_class` is exercised
    /// the way it is at run time.
    fn main_kotlin(project: &Path) -> PathBuf {
        project.join("src").join("main").join("kotlin")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    #[test]
    fn derive_main_class_prefers_the_declared_package() {
        let project = Path::new("/project");
        let file = main_kotlin(project).join("App.kt");

        let class = derive_main_class(&file, "package com.example.app\n\nfun main() {}\n", project);

        assert_eq!(
            class,
            Some("com.example.app.AppKt".to_string()),
            "the JVM class name is the package plus the file stem plus `Kt`"
        );
    }

    #[test]
    fn derive_main_class_tolerates_a_trailing_semicolon() {
        let project = Path::new("/project");
        let file = main_kotlin(project).join("App.kt");

        let class = derive_main_class(&file, "  package com.example;  \nfun main() {}", project);

        assert_eq!(
            class,
            Some("com.example.AppKt".to_string()),
            "a semicolon-terminated package declaration is still valid Kotlin"
        );
    }

    #[test]
    fn derive_main_class_falls_back_to_the_path_under_a_source_root() {
        let project = Path::new("/project");
        let file = main_kotlin(project)
            .join("com")
            .join("example")
            .join("App.kt");

        let class = derive_main_class(&file, "fun main() {}", project);

        assert_eq!(
            class,
            Some("com.example.AppKt".to_string()),
            "with no package declaration the directories under the source root name the class"
        );
    }

    #[test]
    fn derive_main_class_handles_each_source_root_layout() {
        let project = Path::new("/project");
        for root in ["commonMain", "jvmMain"] {
            let file = project
                .join("src")
                .join(root)
                .join("kotlin")
                .join("Main.kt");
            assert_eq!(
                derive_main_class(&file, "fun main() {}", project),
                Some("MainKt".to_string()),
                "src/{root}/kotlin is a recognised source root"
            );
        }
    }

    #[test]
    fn derive_main_class_gives_up_outside_every_source_root() {
        let project = Path::new("/project");
        let file = project.join("scripts").join("Tool.kt");

        assert!(
            derive_main_class(&file, "fun main() {}", project).is_none(),
            "a file outside the known roots has no derivable class name"
        );
    }

    #[test]
    fn detect_main_class_finds_the_entry_point_on_disk() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(
            &main_kotlin(project)
                .join("com")
                .join("example")
                .join("App.kt"),
            "package com.example\n\nfun main() {\n    println(\"hi\")\n}\n",
        );

        assert_eq!(
            detect_main_class(project),
            Some("com.example.AppKt".to_string()),
            "a `fun main(` in a main source set is the project's entry point"
        );
    }

    #[test]
    fn detect_main_class_ignores_sources_without_a_main_function() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        write(
            &main_kotlin(project).join("Util.kt"),
            "package com.example\n\nfun helper() {}\n",
        );

        assert!(
            detect_main_class(project).is_none(),
            "a library with no entry point reports none rather than guessing"
        );
    }

    #[test]
    fn detect_main_class_on_a_project_with_no_sources_is_none() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        assert!(
            detect_main_class(tmp.path()).is_none(),
            "there is nothing to scan, which is not an error"
        );
    }
}
