//! Finding the classes to run when there is no JUnit launcher to scan for them.
//!
//! Without the launcher there is no test discovery, so a test is whatever
//! declares a `fun main()`, named by the class the Kotlin compiler will have
//! produced for its file.

use std::path::{Path, PathBuf};

/// The fully qualified names of test files carrying an entry point.
pub(super) fn detect_test_main_classes(test_sources: &[PathBuf], project_dir: &Path) -> Vec<String> {
    let mut classes = Vec::new();

    for file in test_sources {
        if let Ok(content) = std::fs::read_to_string(file) {
            if content.contains("fun main(") || content.contains("fun main()") {
                if let Some(class_name) = derive_test_class_name(file, &content, project_dir) {
                    classes.push(class_name);
                }
            }
        }
    }

    classes
}

/// The class name `kotlinc` gives a file's top-level declarations.
///
/// A declared `package` is authoritative. Without one, the path under a test
/// root supplies the package, which is why each known root is tried before
/// falling back to the bare file stem.
fn derive_test_class_name(file: &Path, content: &str, project_dir: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_string_lossy();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("package ") {
            let pkg = trimmed.trim_start_matches("package ").trim_end_matches(';').trim();
            return Some(format!("{pkg}.{stem}Kt"));
        }
    }

    let test_roots = [
        project_dir.join("src/test/kotlin"),
        project_dir.join("src/commonTest/kotlin"),
        project_dir.join("src/jvmTest/kotlin"),
    ];

    for root in &test_roots {
        if let Ok(rel) = file.strip_prefix(root) {
            let class = rel
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, ".");
            return Some(format!("{class}Kt"));
        }
    }

    Some(format!("{stem}Kt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_kotlin(project: &Path) -> PathBuf {
        project.join("src").join("test").join("kotlin")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the temp parent directory is writable");
        }
        std::fs::write(path, content).expect("the temp file is writable");
    }

    #[test]
    fn derive_test_class_name_prefers_the_declared_package() {
        let project = Path::new("/project");
        let file = test_kotlin(project).join("AppTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "package com.example\n\nfun main() {}", project),
            Some("com.example.AppTestKt".to_string()),
            "the package declaration names the class the JVM will load"
        );
    }

    #[test]
    fn derive_test_class_name_falls_back_to_the_path_under_a_test_root() {
        let project = Path::new("/project");
        let file = test_kotlin(project).join("com").join("example").join("AppTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "fun main() {}", project),
            Some("com.example.AppTestKt".to_string()),
            "with no package declaration the directories under the test root name the class"
        );
    }

    #[test]
    fn derive_test_class_name_handles_each_test_root_layout() {
        let project = Path::new("/project");
        for root in ["commonTest", "jvmTest"] {
            let file = project.join("src").join(root).join("kotlin").join("SpecTest.kt");
            assert_eq!(
                derive_test_class_name(&file, "fun main() {}", project),
                Some("SpecTestKt".to_string()),
                "src/{root}/kotlin is a recognised test root"
            );
        }
    }

    #[test]
    fn derive_test_class_name_falls_back_to_the_bare_stem_outside_every_root() {
        let project = Path::new("/project");
        let file = project.join("scratch").join("AdHocTest.kt");

        assert_eq!(
            derive_test_class_name(&file, "fun main() {}", project),
            Some("AdHocTestKt".to_string()),
            "a test outside the known roots is assumed to be in the default package"
        );
    }

    #[test]
    fn detect_test_main_classes_collects_only_files_with_an_entry_point() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");
        let project = tmp.path();
        let runnable = test_kotlin(project).join("RunnableTest.kt");
        let plain = test_kotlin(project).join("HelperTest.kt");
        write(&runnable, "package com.example\n\nfun main() {\n    check(true)\n}\n");
        write(&plain, "package com.example\n\nfun helper() {}\n");

        let classes = detect_test_main_classes(&[runnable, plain], project);

        assert_eq!(
            classes,
            vec!["com.example.RunnableTestKt".to_string()],
            "only a test with its own `fun main(` can be launched directly"
        );
    }

    #[test]
    fn detect_test_main_classes_skips_sources_it_cannot_read() {
        let tmp = tempfile::tempdir().expect("a temp dir is available");

        let classes = detect_test_main_classes(&[tmp.path().join("Missing.kt")], tmp.path());

        assert!(
            classes.is_empty(),
            "an unreadable source contributes nothing rather than failing the run"
        );
    }
}
