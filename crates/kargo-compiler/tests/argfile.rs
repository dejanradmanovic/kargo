//! Argfile rendering, and the command line it exists to avoid.

use std::path::{Path, PathBuf};

use kargo_compiler::argfile;
use kargo_compiler::dispatch::TargetCompiler;
use kargo_compiler::env::BuildEnv;
use kargo_compiler::kotlinc::{self, JvmCompiler};
use kargo_compiler::unit::CompilationUnit;
use kargo_core::manifest::Manifest;
use kargo_core::target::KotlinTarget;
use kargo_toolchain::discovery::ToolchainPaths;
use kargo_toolchain::version::KotlinVersion;

/// Windows' cap on a command line. `cmd.exe` is in the path because a Kotlin
/// launcher is a `.bat`, so this is the limit every invocation has to stay
/// under.
const COMMAND_LINE_MAX: usize = 8191;

#[test]
fn a_plain_argument_is_left_alone() {
    let arg = r"-P=plugin:org.jetbrains.kotlin.kapt3:apclasspath=C:\deps\dagger.jar";
    assert_eq!(argfile::line(arg), arg);
}

#[test]
fn an_argument_with_a_space_is_quoted_and_escaped() {
    let arg = r"C:\Program Files\deps\dagger.jar";
    assert_eq!(
        argfile::line(arg),
        "\"C:\\\\Program Files\\\\deps\\\\dagger.jar\"",
        "the parser unescapes inside quotes, so every backslash has to be doubled"
    );
}

#[test]
fn a_quote_inside_an_argument_with_a_space_is_escaped() {
    assert_eq!(argfile::line(r#"-Xfoo="a b""#), r#""-Xfoo=\"a b\"""#);
}

#[test]
fn writing_an_argfile_returns_the_argument_that_passes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("args.txt");

    let arg = argfile::write(
        &path,
        &["-d".to_string(), "out".to_string(), "Main.kt".to_string()],
    )
    .unwrap();

    assert_eq!(arg, format!("@{}", path.display()));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "-d\nout\nMain.kt",
        "one argument per line, which is how the parser reads it"
    );
}

#[test]
fn a_classpath_too_long_for_a_command_line_fits_in_an_argfile() {
    let dir = tempfile::tempdir().unwrap();
    let unit = unit_with_many_dependencies(400, 200);
    let sources = unit.sources.clone();

    let args = kotlinc::build_args(&unit, &sources, "17", &dir.path().join("classes"));

    let command_line = args.join(" ");
    assert!(
        command_line.len() > COMMAND_LINE_MAX,
        "the fixture has to exceed the limit for this to test anything, got {} characters",
        command_line.len()
    );

    let path = dir.path().join("kotlinc-main-args.txt");
    let arg = argfile::write(&path, &args).unwrap();
    assert!(
        arg.len() <= COMMAND_LINE_MAX,
        "the whole command line is now one `@file` argument, got {} characters",
        arg.len()
    );

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        written.lines().count(),
        args.len(),
        "no argument was dropped or split"
    );
    assert!(
        written.contains("dependency-399.jar"),
        "the last classpath entry survived"
    );
    assert!(
        written.contains("Source199.kt"),
        "the last source file survived"
    );
}

#[test]
fn a_dependency_path_with_a_space_survives_a_long_classpath() {
    let dir = tempfile::tempdir().unwrap();
    let mut unit = unit_with_many_dependencies(400, 1);
    unit.classpath
        .push(PathBuf::from(r"C:\Program Files\deps\extra.jar"));

    let sources = unit.sources.clone();
    let args = kotlinc::build_args(&unit, &sources, "17", &dir.path().join("classes"));
    let path = dir.path().join("args.txt");
    argfile::write(&path, &args).unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    let classpath_line = written
        .lines()
        .find(|line| line.contains("dependency-0.jar"))
        .expect("the classpath is one line");
    assert!(
        classpath_line.starts_with('"') && classpath_line.ends_with('"'),
        "a classpath holding a path with a space has to be quoted: {classpath_line}"
    );
    assert!(
        classpath_line.contains(r"C:\\Program Files\\deps\\extra.jar"),
        "and have its backslashes doubled: {classpath_line}"
    );
}

/// The invocation this all exists for: a project with enough dependencies and
/// sources to blow the command-line limit still compiles, because the backend
/// spawns the launcher with one `@file` argument and nothing else.
///
/// Before the argfile this failed on Windows with `The command line is too
/// long.` — the launcher is a `.bat`, so `cmd.exe` sees the whole thing.
#[test]
fn the_jvm_backend_spawns_the_launcher_with_only_an_argfile() {
    let dir = tempfile::tempdir().unwrap();
    let kotlin_home = dir.path().join("kotlin");
    let recorded = fake_kotlinc(&kotlin_home);

    let mut unit = unit_with_many_dependencies(400, 200);
    unit.output_dir = dir.path().join("classes");
    let build_dir = dir.path().join("build");

    let toolchain = ToolchainPaths {
        home: kotlin_home.clone(),
        version: KotlinVersion::new(2, 2, 21),
        kotlinc: kargo_toolchain::discovery::launcher(&kotlin_home, "kotlinc"),
        kotlin_native: None,
    };
    let compiler = JvmCompiler::new(
        KotlinTarget::Jvm,
        toolchain,
        dir.path().join("jdk"),
        "17".to_string(),
    );

    let manifest = Manifest::parse_toml(
        "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nkotlin = \"2.2.21\"\n",
    )
    .unwrap();
    let env = BuildEnv::new(
        &manifest,
        dir.path(),
        &build_dir,
        "jvm",
        "dev",
        "2.2.21",
        &kotlin_home,
        1,
    );

    let output = compiler.compile(&unit, &env).unwrap();
    assert!(output.success, "{:?}", output.diagnostics);

    let command_line = std::fs::read_to_string(&recorded)
        .expect("the stand-in launcher records what it was given")
        .trim()
        .to_string();
    // Rust quotes an argument it passes to a `.bat` whenever the argument
    // holds a character `cmd.exe` would act on, `~` included — which a temp
    // path under a shortened user name (`RUNNER~1`) has. The launcher's own
    // argument parsing takes the quotes back off, so they are not part of
    // what this asserts.
    let command_line = command_line.trim_matches('"');
    let argfile_path = build_dir.join("kotlinc-main-args.txt");
    assert_eq!(
        command_line,
        format!("@{}", argfile_path.display()),
        "one argument, not a classpath and 200 source files"
    );
    assert!(
        std::fs::read_to_string(&argfile_path)
            .unwrap()
            .contains("dependency-399.jar"),
        "and the arguments themselves are in the file"
    );
}

/// A stand-in for the Kotlin launcher that records the command line it was
/// given. On Windows it is a `.bat`, because that is what the real launcher is
/// — and the reason the command line goes through `cmd.exe` and its limit.
fn fake_kotlinc(kotlin_home: &Path) -> PathBuf {
    let bin = kotlin_home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let recorded = bin.join("command-line.txt");
    let launcher = kargo_toolchain::discovery::launcher(kotlin_home, "kotlinc");

    if cfg!(windows) {
        std::fs::write(
            &launcher,
            "@echo off\r\necho.%* > \"%~dp0command-line.txt\"\r\n",
        )
        .unwrap();
    } else {
        std::fs::write(
            &launcher,
            "#!/bin/sh\nprintf '%s' \"$*\" > \"$(dirname \"$0\")/command-line.txt\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    recorded
}

/// A unit whose arguments do not fit on a Windows command line: `jars`
/// dependencies joined into one `-classpath`, plus one argument per source.
fn unit_with_many_dependencies(jars: usize, sources: usize) -> CompilationUnit {
    let root = Path::new("/home/dev/project");
    CompilationUnit {
        name: "main".into(),
        target: KotlinTarget::Jvm,
        sources: (0..sources)
            .map(|i| root.join("src").join(format!("Source{i}.kt")))
            .collect(),
        resource_dirs: vec![],
        classpath: (0..jars)
            .map(|i| {
                root.join(".kargo")
                    .join("dependencies")
                    .join(format!("dependency-{i}.jar"))
            })
            .collect(),
        output_dir: root.join("build").join("classes"),
        compiler_args: vec![],
        is_test: false,
        generated_sources: vec![],
        processor_jars: vec![],
    }
}
